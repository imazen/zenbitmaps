//! Configurable TGA writers for file-order rows and explicit palettes.

use alloc::vec::Vec;
use enough::Stop;
use whereat::at;
use zenpixels::{
    AlphaMode, BitPacking, ChannelOrder, ColorSpace, PixelFormat, PixelView, Primaries, SampleType,
    Transfer,
};

use crate::{BitmapError, Result, UnsupportedKind};

use super::TgaCompression;

/// Which corner of the image is stored first in the TGA file.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[non_exhaustive]
pub enum TgaOrigin {
    /// Bottom scanline first, left-to-right within the scanline.
    #[default]
    BottomLeft,
    /// Bottom scanline first, right-to-left within the scanline.
    BottomRight,
    /// Top scanline first, left-to-right within the scanline.
    TopLeft,
    /// Top scanline first, right-to-left within the scanline.
    TopRight,
}

impl TgaOrigin {
    fn descriptor(self) -> u8 {
        match self {
            Self::BottomLeft => 0,
            Self::BottomRight => 0x10,
            Self::TopLeft => 0x20,
            Self::TopRight => 0x30,
        }
    }
}

/// Legacy TGA scanline interleave, available without a TGA 2.0 footer.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[non_exhaustive]
pub enum TgaInterleave {
    /// Store rows consecutively.
    #[default]
    None,
    /// Store the even rows followed by the odd rows.
    TwoWay,
    /// Store rows in four groups by their origin-relative row index.
    FourWay,
}

impl TgaInterleave {
    fn step(self) -> usize {
        match self {
            Self::None => 1,
            Self::TwoWay => 2,
            Self::FourWay => 4,
        }
    }
}

/// File order, compression, and optional TGA 2.0 color metadata.
#[derive(Clone, Copy, Debug, Default)]
pub struct TgaWriteOptions<'a> {
    compression: TgaCompression,
    origin: TgaOrigin,
    interleave: TgaInterleave,
    gamma: Option<(u16, u16)>,
    aspect: Option<(u16, u16)>,
    extension: bool,
    metadata: TgaMetadata<'a>,
}

impl<'a> TgaWriteOptions<'a> {
    /// Raw bottom-left output.
    pub fn new() -> Self {
        Self::default()
    }
    /// Set raw or run-length storage.
    pub fn with_compression(mut self, compression: TgaCompression) -> Self {
        self.compression = compression;
        self
    }
    /// Select file order. The source view always starts at its top-left.
    pub fn with_origin(mut self, origin: TgaOrigin) -> Self {
        self.origin = origin;
        self
    }
    /// Select a legacy scanline interleave.
    pub fn with_interleave(mut self, interleave: TgaInterleave) -> Self {
        self.interleave = interleave;
        self
    }
    /// Include TGA 2.0 metadata, even when no gamma or aspect is specified.
    pub fn with_extension(mut self, extension: bool) -> Self {
        self.extension = extension;
        self
    }
    /// Add optional extension and developer data.
    pub fn with_metadata(mut self, metadata: TgaMetadata<'a>) -> Self {
        self.metadata = metadata;
        self
    }
    /// Write an exact gamma ratio. Both parts must be nonzero.
    pub fn with_gamma(mut self, numerator: u16, denominator: u16) -> Self {
        self.gamma = Some((numerator, denominator));
        self
    }
    /// Write an exact pixel width-to-height ratio. Both parts must be nonzero.
    pub fn with_pixel_aspect_ratio(mut self, numerator: u16, denominator: u16) -> Self {
        self.aspect = Some((numerator, denominator));
        self
    }
}

/// Optional authored TGA extension and developer records.
#[derive(Clone, Copy, Debug, Default)]
pub struct TgaMetadata<'a> {
    text: Option<super::TgaExtension<'a>>,
    author: Option<&'a str>,
    correction: Option<&'a [u8; 2048]>,
    developer: &'a [(u16, &'a [u8])],
    postage_stamp: Option<&'a PixelView<'a>>,
    scanline_table: bool,
}

impl<'a> TgaMetadata<'a> {
    /// Start with no ancillary records.
    pub fn new() -> Self {
        Self::default()
    }

    /// Preserve text, timestamps, software version and key color from an extension.
    pub fn with_records_from(mut self, extension: super::TgaExtension<'a>) -> Self {
        self.text = Some(extension);
        self
    }

    /// Write an ASCII author name of up to 40 bytes.
    pub fn with_author(mut self, author: &'a str) -> Self {
        self.author = Some(author);
        self
    }

    /// Write the 256 little-endian ARGB16 correction entries.
    pub fn with_color_correction(mut self, table: &'a [u8; 2048]) -> Self {
        self.correction = Some(table);
        self
    }

    /// Write developer tags and payloads in the supplied order.
    pub fn with_developer_entries(mut self, entries: &'a [(u16, &'a [u8])]) -> Self {
        self.developer = entries;
        self
    }

    /// Write a thumbnail in the source image's sample format.
    pub fn with_postage_stamp(mut self, stamp: &'a PixelView<'a>) -> Self {
        self.postage_stamp = Some(stamp);
        self
    }

    /// Include file offsets for each encoded scanline.
    pub fn with_scanline_table(mut self, enabled: bool) -> Self {
        self.scanline_table = enabled;
        self
    }

    fn has_extension(&self) -> bool {
        self.text.is_some()
            || self.author.is_some()
            || self.correction.is_some()
            || self.postage_stamp.is_some()
            || self.scanline_table
    }
}

struct ColorEncoding {
    bits: u8,
    alpha_bits: u8,
    alpha_type: u8,
    swizzle: bool,
    gray: bool,
}

impl ColorEncoding {
    fn from_pixel_format(format: &PixelFormat, options: &TgaWriteOptions<'_>) -> Result<Self> {
        if [options.gamma, options.aspect]
            .into_iter()
            .flatten()
            .any(|(n, d)| n == 0 || d == 0)
        {
            return Err(invalid(
                "TGA gamma and aspect ratios require nonzero components",
            ));
        }
        let alpha_type = match format.alpha() {
            AlphaMode::None => 0,
            AlphaMode::Straight => 3,
            AlphaMode::Premultiplied => 4,
            _ => return Err(invalid("TGA writer needs declared alpha association")),
        };
        let order = format.order();
        let (bits, alpha_bits) = match (format.sample(), format.packing(), order) {
            (SampleType::U8, BitPacking::Full, ChannelOrder::Gray) => (8, 0),
            (SampleType::U8, BitPacking::Full, ChannelOrder::GrayAlpha) => (16, 8),
            (SampleType::U8, BitPacking::Full, ChannelOrder::Rgb | ChannelOrder::Bgr) => (24, 0),
            (SampleType::U8, BitPacking::Full, ChannelOrder::Rgba | ChannelOrder::Bgra) => (32, 8),
            (
                SampleType::U16,
                BitPacking::Bitfields {
                    bits: [5, 5, 5, 0],
                    shifts: [10, 5, 0, _],
                },
                ChannelOrder::Rgb,
            ) => (15, 0),
            (
                SampleType::U16,
                BitPacking::Bitfields {
                    bits: [5, 5, 5, 1],
                    shifts: [10, 5, 0, 15],
                },
                ChannelOrder::Rgba,
            ) => (16, 1),
            _ => {
                return Err(invalid(
                    "TGA writer requires native 8-bit channels or packed RGB555/ARGB1555",
                ));
            }
        };
        let color = format.color().clone().with_alpha(AlphaMode::None);
        if options.gamma.is_some()
            && !matches!(
                color,
                ColorSpace::Untagged { .. }
                    | ColorSpace::Gray { .. }
                    | ColorSpace::Rgb {
                        primaries: Primaries::Unknown,
                        ..
                    }
            )
        {
            return Err(invalid("a gamma-tagged TGA cannot carry RGB primaries"));
        }
        let supported = match (color, options.gamma, format.transfer()) {
            (ColorSpace::Untagged { .. }, _, _) => true,
            (_, None, Some(Transfer::Srgb)) => {
                format.color().clone().with_alpha(AlphaMode::None)
                    == if order.is_gray_family() {
                        ColorSpace::GRAY_SRGB
                    } else {
                        ColorSpace::SRGB
                    }
            }
            (_, Some((n, d)), Some(Transfer::Linear)) => n == d,
            (_, Some((n, d)), Some(Transfer::Gamma(gamma))) => {
                gamma.exponent() == f32::from(n) / f32::from(d)
            }
            _ => false,
        };
        if !supported {
            return Err(invalid("TGA gamma must match the input transfer"));
        }
        Ok(Self {
            bits,
            alpha_bits,
            alpha_type,
            gray: order.is_gray_family(),
            swizzle: format.sample() == SampleType::U8
                && matches!(order, ChannelOrder::Rgb | ChannelOrder::Rgba),
        })
    }

    fn write_pixel(&self, pixel: &[u8], out: &mut Vec<u8>) {
        let at = out.len();
        out.extend_from_slice(pixel);
        if self.swizzle {
            out.swap(at, at + 2);
        } else if matches!(self.bits, 15 | 16) && !self.gray && cfg!(target_endian = "big") {
            out.swap(at, at + 1);
        }
    }
}

pub(crate) fn encode(
    pixels: PixelView<'_>,
    palette: Option<(PixelView<'_>, u16)>,
    options: TgaWriteOptions<'_>,
    stop: &dyn Stop,
) -> Result<Vec<u8>> {
    let (width, height) = (pixels.width(), pixels.height());
    if !(1..=u32::from(u16::MAX)).contains(&width) || !(1..=u32::from(u16::MAX)).contains(&height) {
        return Err(at!(BitmapError::DimensionsTooLarge { width, height }));
    }
    let rle = options.compression == TgaCompression::RunLength;
    let mut output = Vec::new();
    let mut scanlines = Vec::new();
    if options.metadata.scanline_table {
        reserve(&mut scanlines, height as usize * 4)?;
    }
    reserve(&mut output, 18)?;
    output.resize(18, 0);
    output[12..14].copy_from_slice(&(width as u16).to_le_bytes());
    output[14..16].copy_from_slice(&(height as u16).to_le_bytes());
    let (color, image_type, pixel_bits, index_bounds) = if let Some((palette, start)) = &palette {
        let colors = palette.width();
        let end = u32::from(*start)
            .checked_add(colors)
            .filter(|&end| end <= 65_536)
            .ok_or_else(|| invalid("TGA palette range exceeds 65536"))?;
        if palette.height() != 1 || !(1..=u32::from(u16::MAX)).contains(&colors) {
            return Err(invalid(
                "TGA palette must have one row with 1 through 65535 entries",
            ));
        }
        let color = ColorEncoding::from_pixel_format(palette.format(), &options)?;
        let index = pixels.format().layout();
        if color.gray
            || index.order() != ChannelOrder::Generic(1)
            || !index.packing().is_full()
            || !matches!(index.sample(), SampleType::U8 | SampleType::U16)
        {
            return Err(invalid(
                "TGA palette images require RGB entries and generic U8/U16 indices",
            ));
        }
        output[1] = 1;
        output[3..5].copy_from_slice(&start.to_le_bytes());
        output[5..7].copy_from_slice(&(colors as u16).to_le_bytes());
        output[7] = color.bits;
        let bpp = palette.format().layout().bytes_per_pixel();
        reserve(&mut output, colors as usize * bpp)?;
        for pixel in palette.row(0)[..colors as usize * bpp].chunks_exact(bpp) {
            color.write_pixel(pixel, &mut output);
        }
        (
            color,
            1,
            (index.sample().byte_size() * 8) as u8,
            Some(u32::from(*start)..end),
        )
    } else {
        let color = ColorEncoding::from_pixel_format(pixels.format(), &options)?;
        let image_type = if color.gray { 3 } else { 2 };
        let bits = color.bits;
        (color, image_type, bits, None)
    };
    output[2] = image_type + if rle { 8 } else { 0 };
    output[16] = pixel_bits;
    let step = options.interleave.step();
    let metadata = &options.metadata;
    let write_extension = options.extension
        || options.gamma.is_some()
        || options.aspect.is_some()
        || color.alpha_type == 4
        || metadata.has_extension();
    if step != 1 && (write_extension || !metadata.developer.is_empty()) {
        return Err(invalid(
            "legacy TGA interleave cannot be combined with a TGA 2.0 footer",
        ));
    }
    let descriptor = options.origin.descriptor() | ((step as u8).trailing_zeros() as u8) << 6;
    output[17] = descriptor | color.alpha_bits;
    let bpp = pixels.format().layout().bytes_per_pixel();
    let row_bytes = width as usize * bpp;
    let mut row = Vec::new();
    reserve(&mut row, row_bytes)?;
    let pixel_start = output.len();
    for file_y in 0..height {
        if options.metadata.scanline_table {
            scanlines.extend_from_slice(&offset(&output)?.to_le_bytes());
        }
        stop.check()
            .map_err(|reason| at!(BitmapError::from(reason)))?;
        let row_from_origin =
            super::decode::origin_row(height as usize, step, file_y as usize) as u32;
        let source_y = if descriptor & 0x20 != 0 {
            row_from_origin
        } else {
            height - row_from_origin - 1
        };
        let data = &pixels.row(source_y)[..row_bytes];
        row.clear();
        for x in 0..width as usize {
            let source_x = if descriptor & 0x10 != 0 {
                width as usize - x - 1
            } else {
                x
            };
            let pixel = &data[source_x * bpp..(source_x + 1) * bpp];
            if let Some(bounds) = &index_bounds {
                let code = match pixel {
                    [byte] => u16::from(*byte),
                    [a, b] => u16::from_ne_bytes([*a, *b]),
                    _ => unreachable!("index format validated"),
                };
                if !bounds.contains(&u32::from(code)) {
                    return Err(invalid("TGA index is outside its palette"));
                }
                row.extend_from_slice(&code.to_le_bytes()[..bpp]);
            } else {
                color.write_pixel(pixel, &mut row);
            }
        }
        reserve(
            &mut output,
            row_bytes + if rle { width as usize } else { 0 },
        )?;
        if rle {
            super::encode::write_rle_row(&row, bpp, &mut output);
        } else {
            output.extend_from_slice(&row);
        }
    }
    let developer_offset = write_developer(&mut output, metadata.developer, stop)?;
    let mut extension_offset = 0;
    if write_extension {
        use super::extension::SIZE;
        let mut extension = [0u8; SIZE];
        extension[..2].copy_from_slice(&(SIZE as u16).to_le_bytes());
        if let Some(previous) = metadata.text {
            extension[2..474].copy_from_slice(&previous.bytes()[2..474]);
        }
        if let Some(author) = metadata.author {
            if !author.is_ascii() || author.len() > 40 || author.as_bytes().contains(&0) {
                return Err(invalid(
                    "TGA author must be ASCII, at most 40 bytes, without NUL",
                ));
            }
            extension[2..43].fill(0);
            extension[2..2 + author.len()].copy_from_slice(author.as_bytes());
        }
        for (at, ratio) in [(474, options.aspect), (478, options.gamma)] {
            if let Some((n, d)) = ratio {
                extension[at..at + 2].copy_from_slice(&n.to_le_bytes());
                extension[at + 2..at + 4].copy_from_slice(&d.to_le_bytes());
            }
        }
        if !scanlines.is_empty() {
            extension[490..494].copy_from_slice(&append(&mut output, &scanlines)?.to_le_bytes());
        }
        if let Some(table) = metadata.correction {
            extension[482..486].copy_from_slice(&append(&mut output, table)?.to_le_bytes());
        }
        if let Some(stamp) = metadata.postage_stamp {
            let w = stamp.width() as usize;
            let h = stamp.height() as usize;
            if stamp.format() != pixels.format()
                || !(1..=255).contains(&w)
                || !(1..=255).contains(&h)
            {
                return Err(invalid(
                    "TGA stamp must match the image format and fit within 255 pixels per side",
                ));
            }
            let stamp_options = TgaWriteOptions {
                compression: TgaCompression::Uncompressed,
                metadata: TgaMetadata::new(),
                extension: false,
                ..options
            };
            let encoded = encode(stamp.clone(), palette, stamp_options, stop)?;
            let stamp_offset = append(&mut output, &[w as u8, h as u8])?;
            append(
                &mut output,
                &encoded[pixel_start..pixel_start + w * h * bpp],
            )?;
            extension[486..490].copy_from_slice(&stamp_offset.to_le_bytes());
        }
        extension[494] = color.alpha_type;
        extension_offset = append(&mut output, &extension)?;
    }
    if extension_offset != 0 || developer_offset != 0 {
        reserve(&mut output, 26)?;
        output.extend_from_slice(&extension_offset.to_le_bytes());
        output.extend_from_slice(&developer_offset.to_le_bytes());
        output.extend_from_slice(super::extension::SIGNATURE);
    }
    Ok(output)
}

fn write_developer(output: &mut Vec<u8>, entries: &[(u16, &[u8])], stop: &dyn Stop) -> Result<u32> {
    if entries.is_empty() {
        return Ok(0);
    }
    let count =
        u16::try_from(entries.len()).map_err(|_| invalid("too many TGA developer entries"))?;
    let mut directory = Vec::new();
    reserve(&mut directory, 2 + entries.len() * 10)?;
    directory.extend_from_slice(&count.to_le_bytes());
    for (tag, payload) in entries {
        stop.check()
            .map_err(|reason| at!(BitmapError::from(reason)))?;
        let len = u32::try_from(payload.len())
            .map_err(|_| invalid("TGA developer payload exceeds u32"))?;
        let location = offset(output)?;
        location
            .checked_add(len)
            .ok_or_else(|| invalid("TGA developer data exceeds u32"))?;
        reserve(output, payload.len())?;
        for chunk in payload.chunks(16384) {
            stop.check()
                .map_err(|reason| at!(BitmapError::from(reason)))?;
            output.extend_from_slice(chunk);
        }
        directory.extend_from_slice(&tag.to_le_bytes());
        directory.extend_from_slice(&location.to_le_bytes());
        directory.extend_from_slice(&len.to_le_bytes());
    }
    append(output, &directory)
}

fn offset(output: &[u8]) -> Result<u32> {
    u32::try_from(output.len()).map_err(|_| invalid("TGA metadata offset exceeds u32"))
}

fn append(output: &mut Vec<u8>, bytes: &[u8]) -> Result<u32> {
    let at = offset(output)?;
    reserve(output, bytes.len())?;
    output.extend_from_slice(bytes);
    Ok(at)
}

fn invalid(message: &'static str) -> crate::At<BitmapError> {
    at!(BitmapError::UnsupportedVariant(
        UnsupportedKind::Feature,
        message.into()
    ))
}

fn reserve(output: &mut Vec<u8>, additional: usize) -> Result<()> {
    output
        .try_reserve(additional)
        .map_err(|_| at!(BitmapError::OutOfMemory("TGA output".into())))
}
