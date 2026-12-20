//! Explicit indexed and bitfield BMP writers.

use alloc::vec::Vec;
use enough::Stop;
use whereat::at;
use zenpixels::{
    AlphaMode, BitPacking, ChannelOrder, ColorSpace, PixelFormat, PixelView, SampleType,
};

use crate::{BitmapError, Result, UnsupportedKind};

const FILE_HEADER: usize = 14;
const INFO_HEADER: usize = 40;

/// Select a Windows indexed raster representation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum BmpIndexEncoding {
    /// 1-bit uncompressed indexed pixels.
    Indexed1,
    /// 2-bit uncompressed indexed pixels.
    Indexed2,
    /// 4-bit uncompressed indexed pixels.
    Indexed4,
    /// 8-bit uncompressed indexed pixels.
    Indexed8,
    /// 4-bit indexed pixels with Windows RLE4 compression.
    Rle4,
    /// 8-bit indexed pixels with Windows RLE8 compression.
    Rle8,
}

impl BmpIndexEncoding {
    fn depth(self) -> usize {
        match self {
            Self::Indexed1 => 1,
            Self::Indexed2 => 2,
            Self::Indexed4 | Self::Rle4 => 4,
            Self::Indexed8 | Self::Rle8 => 8,
        }
    }

    fn compression(self) -> u32 {
        match self {
            Self::Rle8 => 1,
            Self::Rle4 => 2,
            _ => 0,
        }
    }
}

/// On-disk representation of Gray8 BMPs.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[non_exhaustive]
pub enum BmpGrayEncoding {
    /// Write an explicit identity palette for interoperability.
    #[default]
    Palette,
    /// Use the historical implicit ramp for readers that understand it.
    Implicit,
}

/// File-order and physical-resolution options for BMP writers.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BmpRasterOptions {
    top_down: bool,
    pub(super) gray_encoding: BmpGrayEncoding,
    pels_per_meter: [u32; 2],
}

impl Default for BmpRasterOptions {
    fn default() -> Self {
        Self::new()
    }
}

impl BmpRasterOptions {
    /// Bottom-up rows, approximately 72 DPI.
    pub const fn new() -> Self {
        Self {
            top_down: false,
            gray_encoding: BmpGrayEncoding::Palette,
            pels_per_meter: [2835; 2],
        }
    }

    /// Store rows in top-down order. Compressed Windows RLE requires bottom-up rows.
    pub const fn with_top_down(mut self, top_down: bool) -> Self {
        self.top_down = top_down;
        self
    }

    /// Select the encoding of Gray8 views.
    pub const fn with_gray_encoding(mut self, gray_encoding: BmpGrayEncoding) -> Self {
        self.gray_encoding = gray_encoding;
        self
    }

    /// Set the exact horizontal and vertical samples per meter. Zero is unspecified.
    pub const fn with_pels_per_meter(mut self, x: u32, y: u32) -> Self {
        self.pels_per_meter = [x, y];
        self
    }

    pub(super) fn source_y(self, file_row: u32, height: u32) -> u32 {
        if self.top_down {
            file_row
        } else {
            height - file_row - 1
        }
    }
    pub(super) fn write_raster_fields(self, output: &mut [u8], height: u32) -> Result<()> {
        if self
            .pels_per_meter
            .iter()
            .any(|&value| value > i32::MAX as u32)
        {
            return Err(invalid("BMP resolution does not fit a signed 32-bit field"));
        }
        let height = if self.top_down {
            -(height as i32)
        } else {
            height as i32
        };
        output[22..26].copy_from_slice(&height.to_le_bytes());
        output[38..42].copy_from_slice(&self.pels_per_meter[0].to_le_bytes());
        output[42..46].copy_from_slice(&self.pels_per_meter[1].to_le_bytes());
        Ok(())
    }
}

pub(crate) fn encode_indexed(
    indices: PixelView<'_>,
    palette: PixelView<'_>,
    encoding: BmpIndexEncoding,
    options: BmpRasterOptions,
    stop: &dyn Stop,
) -> Result<Vec<u8>> {
    let depth = encoding.depth();
    let compression = encoding.compression();
    if options.top_down && compression != 0 {
        return Err(invalid("Windows RLE does not support top-down rows"));
    }
    let layout = indices.format().layout();
    if layout.sample() != SampleType::U8
        || !layout.packing().is_full()
        || !matches!(
            layout.order(),
            ChannelOrder::Generic(1) | ChannelOrder::Gray
        )
    {
        return Err(invalid("BMP palette indices require a one-channel U8 view"));
    }
    let palette_bgr = match palette.format() {
        format if format == &PixelFormat::RGB8_SRGB => false,
        format if format == &PixelFormat::BGR8_SRGB => true,
        _ => return Err(invalid("BMP palettes require RGB8 or BGR8 sRGB")),
    };
    let palette_len = palette.width() as usize;
    if palette.height() != 1 || !(1..=1 << depth).contains(&palette_len) {
        return Err(invalid(
            "BMP palette size does not fit the selected index depth",
        ));
    }
    let (width, height) = (indices.width(), indices.height());
    let header_size = FILE_HEADER + INFO_HEADER + palette_len * 4;
    let mut output = header(
        width,
        height,
        depth as u16,
        compression,
        INFO_HEADER,
        header_size,
        options,
    )?;
    output[46..50].copy_from_slice(&(palette_len as u32).to_le_bytes());
    for (entry, rgb) in output[54..]
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(palette.row(0).as_chunks::<3>().0)
    {
        let [r, g, b] = if palette_bgr {
            [rgb[2], rgb[1], rgb[0]]
        } else {
            *rgb
        };
        *entry = [b, g, r, 0];
    }
    let w = width as usize;
    let row_bytes = w
        .checked_mul(depth)
        .ok_or_else(|| at!(BitmapError::DimensionsTooLarge { width, height }))?
        .div_ceil(32)
        * 4;
    for y in 0..height {
        stop.check()
            .map_err(|reason| at!(BitmapError::from(reason)))?;
        let codes = &indices.row(options.source_y(y, height))[..w];
        if codes.iter().any(|&code| usize::from(code) >= palette_len) {
            return Err(invalid("BMP index is outside its palette"));
        }
        if compression == 0 {
            reserve(&mut output, row_bytes)?;
            let start = output.len();
            output.resize(start + row_bytes, 0);
            let row = &mut output[start..];
            if depth == 8 {
                row[..w].copy_from_slice(codes);
            } else {
                for (i, &code) in codes.iter().enumerate() {
                    row[i * depth / 8] |= code << (8 - depth - (i * depth % 8));
                }
            }
        } else {
            let capacity = w
                .checked_mul(2)
                .and_then(|n| n.checked_add(2))
                .ok_or_else(|| at!(BitmapError::DimensionsTooLarge { width, height }))?;
            reserve(&mut output, capacity)?;
            write_rle_row(codes, depth, &mut output);
            output.extend_from_slice(&[0, 0]);
        }
    }
    if compression != 0 {
        reserve(&mut output, 2)?;
        output.extend_from_slice(&[0, 1]);
    }
    finish(output, header_size)
}

fn write_rle_row(mut codes: &[u8], depth: usize, out: &mut Vec<u8>) {
    while let Some((&initial, _)) = codes.split_first() {
        let second = codes.get(1).copied().unwrap_or(initial);
        let pair = if depth == 4 {
            [initial, second]
        } else {
            [initial; 2]
        };
        let run = codes
            .iter()
            .take(255)
            .enumerate()
            .take_while(|(i, code)| **code == pair[*i & 1])
            .count();
        if run >= 3 || run == codes.len() {
            let code = if depth == 4 {
                (initial << 4) | second
            } else {
                initial
            };
            out.extend_from_slice(&[run as u8, code]);
            codes = &codes[run..];
        } else {
            let count = codes.len().min(255);
            if count < 3 {
                let code = if depth == 4 { initial << 4 } else { initial };
                out.extend_from_slice(&[1, code]);
                codes = &codes[1..];
                continue;
            }
            out.extend_from_slice(&[0, count as u8]);
            let literal = &codes[..count];
            let bytes = if depth == 4 {
                for pair in literal.chunks(2) {
                    out.push((pair[0] << 4) | pair.get(1).copied().unwrap_or(0));
                }
                count.div_ceil(2)
            } else {
                out.extend_from_slice(literal);
                count
            };
            if bytes % 2 != 0 {
                out.push(0);
            }
            codes = &codes[count..];
        }
    }
}

pub(crate) fn encode_bitfields(
    pixels: PixelView<'_>,
    options: BmpRasterOptions,
    stop: &dyn Stop,
) -> Result<Vec<u8>> {
    let format = pixels.format();
    let BitPacking::Bitfields { bits, shifts } = format.packing() else {
        return Err(invalid(
            "BMP bitfields require a bitfield-packed pixel view",
        ));
    };
    let bpp = format.sample().byte_size();
    if !matches!(format.sample(), SampleType::U16 | SampleType::U32)
        || !matches!(format.order(), ChannelOrder::Rgb | ChannelOrder::Rgba)
        || !(format.color() == &ColorSpace::SRGB || format.color() == &ColorSpace::SRGB_ALPHA)
        || !matches!(format.alpha(), AlphaMode::None | AlphaMode::Straight)
    {
        return Err(invalid(
            "BMP bitfields require sRGB RGB or straight RGBA packed in U16 or U32",
        ));
    }
    let (width, height) = (pixels.width(), pixels.height());
    let data_offset = FILE_HEADER + 108;
    let mut output = header(
        width,
        height,
        (bpp * 8) as u16,
        3,
        108,
        data_offset,
        options,
    )?;
    for i in 0..4 {
        let mask = if bits[i] == 0 {
            0
        } else {
            ((1u64 << bits[i]) - 1) << shifts[i]
        };
        output[54 + i * 4..58 + i * 4].copy_from_slice(&(mask as u32).to_le_bytes());
    }
    output[70..74].copy_from_slice(&0x7352_4742u32.to_le_bytes());
    let active = (width as usize)
        .checked_mul(bpp)
        .ok_or_else(|| at!(BitmapError::DimensionsTooLarge { width, height }))?;
    let stride = active
        .checked_add(3)
        .ok_or_else(|| at!(BitmapError::DimensionsTooLarge { width, height }))?
        & !3;
    for y in 0..height {
        stop.check()
            .map_err(|reason| at!(BitmapError::from(reason)))?;
        reserve(&mut output, stride)?;
        let row = &pixels.row(options.source_y(y, height))[..active];
        if cfg!(target_endian = "little") {
            output.extend_from_slice(row);
        } else if bpp == 2 {
            for &word in row.as_chunks::<2>().0 {
                output.extend_from_slice(&u16::from_ne_bytes(word).to_le_bytes());
            }
        } else {
            for &word in row.as_chunks::<4>().0 {
                output.extend_from_slice(&u32::from_ne_bytes(word).to_le_bytes());
            }
        }
        output.extend(core::iter::repeat_n(0, stride - active));
    }
    finish(output, data_offset)
}

fn header(
    width: u32,
    height: u32,
    bits: u16,
    compression: u32,
    dib_len: usize,
    offset: usize,
    options: BmpRasterOptions,
) -> Result<Vec<u8>> {
    if width == 0 || height == 0 || width > i32::MAX as u32 || height > i32::MAX as u32 {
        return Err(at!(BitmapError::DimensionsTooLarge { width, height }));
    }
    let mut output = Vec::new();
    reserve(&mut output, offset)?;
    output.resize(offset, 0);
    output[..2].copy_from_slice(b"BM");
    output[10..14].copy_from_slice(&(offset as u32).to_le_bytes());
    output[14..18].copy_from_slice(&(dib_len as u32).to_le_bytes());
    output[18..22].copy_from_slice(&width.to_le_bytes());
    output[26..28].copy_from_slice(&1_u16.to_le_bytes());
    output[28..30].copy_from_slice(&bits.to_le_bytes());
    output[30..34].copy_from_slice(&compression.to_le_bytes());
    options.write_raster_fields(&mut output, height)?;
    Ok(output)
}

fn finish(mut output: Vec<u8>, offset: usize) -> Result<Vec<u8>> {
    let size = u32::try_from(output.len()).map_err(|_| invalid("BMP file exceeds 4 GiB"))?;
    output[2..6].copy_from_slice(&size.to_le_bytes());
    output[34..38].copy_from_slice(&(size - offset as u32).to_le_bytes());
    Ok(output)
}

fn reserve(output: &mut Vec<u8>, size: usize) -> Result<()> {
    output
        .try_reserve(size)
        .map_err(|_| at!(BitmapError::OutOfMemory("BMP output".into())))
}

fn invalid(message: &'static str) -> crate::At<BitmapError> {
    at!(BitmapError::UnsupportedVariant(
        UnsupportedKind::Feature,
        message.into()
    ))
}
