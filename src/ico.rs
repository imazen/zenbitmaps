//! Windows icons with PNG and classic bitmap entries.

use alloc::vec::Vec;
use whereat::at;
pub use zencodec::SharedPulse;
use zencodec::encode::{EncodeJob as _, Encoder as _, EncoderConfig as _};
use zenpixels::{
    AlphaMode, BitPacking, ColorSpace, PixelBuf, PixelFormat, PixelView, SampleLayout,
};

use crate::decode::buffer_error;
use crate::embedded::{
    append, bad_data, bad_header, decode_png, dimensions_match, le16, le32, max_memory, stop_check,
};
use crate::limits::check_output_size;
use crate::{BitmapError, Limits, Result, Stop, UnsupportedKind};

const DIRECTORY_ENTRY_LEN: usize = 16;
const PNG_SIGNATURE: &[u8; 8] = b"\x89PNG\r\n\x1a\n";

/// A borrowed Windows icon directory. Entries are decoded independently, so
/// selecting one image does not allocate or decode the other resolutions.
#[derive(Debug)]
pub struct Ico<'a> {
    data: &'a [u8],
    count: u16,
}

impl<'a> Ico<'a> {
    /// Read the ICO directory. Individual payloads are checked on access.
    pub fn parse(data: &'a [u8]) -> Result<Self> {
        if !data.starts_with(&[0, 0, 1, 0]) {
            return Err(at!(BitmapError::UnrecognizedFormat));
        }
        if data.len() < 6 {
            return Err(at!(BitmapError::UnexpectedEof));
        }
        let count = le16(data, 4);
        if count == 0 {
            return Err(bad_header("empty ICO directory"));
        }
        if data.len() < 6 + usize::from(count) * DIRECTORY_ENTRY_LEN {
            return Err(at!(BitmapError::UnexpectedEof));
        }
        Ok(Self { data, count })
    }

    /// Number of images in the directory.
    pub const fn entry_count(&self) -> u16 {
        self.count
    }

    /// Directory-declared width and height in pixels for an image.
    pub fn dimensions(&self, index: u16) -> Result<(u32, u32)> {
        let entry = self.entry(index)?;
        let dimension = |value| if value == 0 { 256 } else { u32::from(value) };
        Ok((dimension(entry[0]), dimension(entry[1])))
    }

    /// Decode one image, applying the AND mask for classic entries without
    /// meaningful per-pixel alpha. Screen-invert pixels become transparent
    /// while retaining their XOR color samples.
    pub fn decode(&self, index: u16, limits: Option<&Limits>, stop: impl Stop) -> Result<PixelBuf> {
        stop_check(&stop)?;
        let entry = self.entry(index)?;
        let start = le32(entry, 12) as usize;
        let len = le32(entry, 8) as usize;
        let end = start
            .checked_add(len)
            .ok_or_else(|| bad_header("ICO entry range overflow"))?;
        if start < 6 + usize::from(self.count) * DIRECTORY_ENTRY_LEN || len == 0 {
            return Err(bad_header("ICO entry overlaps the directory or is empty"));
        }
        let payload = self
            .data
            .get(start..end)
            .ok_or_else(|| at!(BitmapError::UnexpectedEof))?;
        let dimensions = self.dimensions(index)?;
        if payload.starts_with(PNG_SIGNATURE) {
            decode_png(payload, dimensions, limits, &stop)
        } else {
            decode_bitmap(payload, dimensions, limits, &stop)
        }
    }

    fn entry(&self, index: u16) -> Result<&[u8]> {
        if index >= self.count {
            return Err(bad_header("ICO entry index out of range"));
        }
        let start = 6 + usize::from(index) * DIRECTORY_ENTRY_LEN;
        Ok(&self.data[start..start + DIRECTORY_ENTRY_LEN])
    }
}

/// Choose the file representation of one icon image.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub enum IcoEntry<'a> {
    /// PNG with straight RGBA8 samples.
    Png(PixelView<'a>),
    /// Classic Windows bitmap with straight RGBA8 or BGRA8 samples and an AND mask.
    Bitmap(PixelView<'a>),
    /// Classic palette-based entry with explicit source indices and optional opacity.
    Indexed {
        indices: PixelView<'a>,
        palette: PixelView<'a>,
        encoding: crate::BmpIndexEncoding,
        opacity: Option<PixelView<'a>>,
    },
    /// Classic packed 16- or 32-bit bitmap with optional binary opacity.
    Bitfields {
        pixels: PixelView<'a>,
        opacity: Option<PixelView<'a>>,
    },
    /// Classic 24-bit bitmap with optional binary opacity.
    Rgb24 {
        pixels: PixelView<'a>,
        opacity: Option<PixelView<'a>>,
    },
}

/// Encode a multi-image icon with straight-alpha RGBA8 PNG entries.
/// RGB under fully transparent pixels and the zenpixels color description are
/// passed through to the PNG encoder. Each dimension must be 1 through 256.
pub fn encode(images: &[PixelView<'_>], pulse: SharedPulse) -> Result<Vec<u8>> {
    write_entries(
        images.iter().cloned().map(IcoEntry::Png),
        images.len(),
        pulse,
    )
}

/// Encode a multi-image ICO directory with independently chosen PNG or bitmap entries.
/// Each image dimension must be 1 through 256.
pub fn encode_entries(images: &[IcoEntry<'_>], pulse: SharedPulse) -> Result<Vec<u8>> {
    write_entries(images.iter().cloned(), images.len(), pulse)
}

fn write_entries<'a>(
    images: impl Iterator<Item = IcoEntry<'a>>,
    count: usize,
    pulse: SharedPulse,
) -> Result<Vec<u8>> {
    stop_check(&pulse)?;
    let count = u16::try_from(count).map_err(|_| bad_header("too many ICO entries"))?;
    if count == 0 {
        return Err(bad_header("empty ICO directory"));
    }
    let header_len = 6 + usize::from(count) * DIRECTORY_ENTRY_LEN;
    let mut file = bytemuck::allocation::try_zeroed_vec(header_len)
        .map_err(|_| at!(BitmapError::OutOfMemory("ICO directory".into())))?;
    file[..4].copy_from_slice(&[0, 0, 1, 0]);
    file[4..6].copy_from_slice(&count.to_le_bytes());

    for (index, image) in images.enumerate() {
        stop_check(&pulse)?;
        let view = match &image {
            IcoEntry::Bitmap(view) | IcoEntry::Png(view) => view,
            IcoEntry::Indexed { indices, .. } => indices,
            IcoEntry::Bitfields { pixels, .. } | IcoEntry::Rgb24 { pixels, .. } => pixels,
        };
        crate::require_display_order(view)?;
        if let IcoEntry::Indexed { palette, .. } = &image {
            crate::require_display_order(palette)?;
        }
        let (width, height) = (view.width(), view.height());
        if !(1..=256).contains(&width) || !(1..=256).contains(&height) {
            return Err(bad_header("ICO dimensions must be 1 through 256"));
        }
        let (bytes, depth, colors) = encode_entry(image, pulse.clone())?;
        let offset = u32::try_from(file.len()).map_err(|_| bad_header("ICO file exceeds 4 GiB"))?;
        let len = u32::try_from(bytes.len()).map_err(|_| bad_header("ICO entry exceeds 4 GiB"))?;
        offset
            .checked_add(len)
            .ok_or_else(|| bad_header("ICO file exceeds 4 GiB"))?;
        let start = 6 + index * DIRECTORY_ENTRY_LEN;
        let entry = &mut file[start..start + DIRECTORY_ENTRY_LEN];
        entry[0] = width as u8;
        entry[1] = height as u8;
        entry[2] = colors;
        entry[4..6].copy_from_slice(&1u16.to_le_bytes());
        entry[6..8].copy_from_slice(&depth.to_le_bytes());
        entry[8..12].copy_from_slice(&len.to_le_bytes());
        entry[12..16].copy_from_slice(&offset.to_le_bytes());
        append(&mut file, &bytes)?;
    }
    Ok(file)
}

fn encode_entry(image: IcoEntry<'_>, pulse: SharedPulse) -> Result<(Vec<u8>, u16, u8)> {
    use crate::{BmpIndexEncoding, BmpRasterOptions, PixelLayout};
    let options = BmpRasterOptions::new();
    let (bitmap, view, opacity, colors) = match image {
        IcoEntry::Bitmap(view) => {
            return Ok((encode_bitmap(view, &pulse)?, 32, 0));
        }
        IcoEntry::Png(view) => {
            return Ok((encode_png(view, pulse)?, 32, 0));
        }
        IcoEntry::Indexed {
            indices,
            palette,
            encoding,
            opacity,
        } => {
            if matches!(encoding, BmpIndexEncoding::Rle4 | BmpIndexEncoding::Rle8) {
                return Err(bad_header(
                    "classic ICO indexed entries use uncompressed storage",
                ));
            }
            let colors = palette.width() as u8;
            let bitmap = crate::bmp::variants::encode_indexed(
                indices.clone(),
                palette,
                encoding,
                options,
                &pulse,
            )?;
            (bitmap, indices, opacity, colors)
        }
        IcoEntry::Bitfields { pixels, opacity } => {
            if opacity.is_some() && pixels.format().layout().order().has_alpha_slot() {
                return Err(bad_header(
                    "ICO opacity view requires bitfields without an alpha mask",
                ));
            }
            let bitmap = crate::bmp::variants::encode_bitfields(pixels.clone(), options, &pulse)?;
            (bitmap, pixels, opacity, 0)
        }
        IcoEntry::Rgb24 { pixels, opacity } => {
            let (width, height) = (pixels.width(), pixels.height());
            let layout = if pixels.format() == &PixelFormat::RGB8_SRGB {
                PixelLayout::Rgb8
            } else if pixels.format() == &PixelFormat::BGR8_SRGB {
                PixelLayout::Bgr8
            } else {
                return Err(bad_header("24-bit ICO requires RGB8 or BGR8 sRGB"));
            };
            let contiguous = pixels.to_contiguous_bytes().map_err(buffer_error)?;
            let bitmap = crate::bmp::encode::encode_bmp(
                &contiguous,
                width,
                height,
                layout,
                false,
                None,
                &pulse,
            )?;
            (bitmap, pixels, opacity, 0)
        }
    };
    let depth = le16(&bitmap, 28);
    let bytes = finish_bitmap(bitmap, &view, opacity.as_ref(), 0, &pulse)?;
    Ok((bytes, depth, colors))
}

fn encode_png(view: PixelView<'_>, pulse: SharedPulse) -> Result<Vec<u8>> {
    if view.format().layout() != SampleLayout::RGBA8 || view.format().alpha() != AlphaMode::Straight
    {
        return Err(at!(BitmapError::UnsupportedVariant(
            UnsupportedKind::Feature,
            "ICO PNG encoding requires straight RGBA8".into(),
        )));
    }
    let output = zenpng::PngEncoderConfig::new()
        .with_preserve_transparent_rgb(true)
        .with_downcast(zenpng::DowncastFlags::none())
        .with_max_threads(1)
        .job()
        .with_pulse(pulse)
        .encoder()
        .and_then(|encoder| encoder.encode(view))
        .map_err(|error| {
            if let Some(zenpng::PngError::Stopped(reason)) = zencodec::errors::find_cause(&error) {
                at!(BitmapError::from(*reason))
            } else {
                bad_data(error)
            }
        })?;
    Ok(output.into_vec())
}

fn encode_bitmap(view: PixelView<'_>, stop: &dyn Stop) -> Result<Vec<u8>> {
    use crate::{PixelLayout, bmp::color::EmbeddedProfile};
    let reject = || {
        at!(BitmapError::UnsupportedVariant(
            UnsupportedKind::Feature,
            "ICO bitmap encoding requires straight RGBA8 or BGRA8 with sRGB or an RGB ICC profile"
                .into(),
        ))
    };
    let format = view.format();
    let layout = match format.layout() {
        SampleLayout::RGBA8 => PixelLayout::Rgba8,
        SampleLayout::BGRA8 => PixelLayout::Bgra8,
        _ => return Err(reject()),
    };
    if format.alpha() != AlphaMode::Straight {
        return Err(reject());
    }
    let profile = match format.color() {
        ColorSpace::Icc {
            profile, intent, ..
        } => Some(EmbeddedProfile::new(profile, *intent).ok_or_else(reject)?),
        color if color == &ColorSpace::SRGB_ALPHA => None,
        _ => return Err(reject()),
    };
    let (width, height) = (view.width(), view.height());
    let pixels = view.to_contiguous_bytes().map_err(buffer_error)?;
    let output =
        crate::bmp::encode::encode_bmp(&pixels, width, height, layout, true, profile, stop)?;
    finish_bitmap(
        output,
        &view,
        None,
        profile.map_or(0, |p| p.bytes.len()),
        stop,
    )
}

fn finish_bitmap(
    mut output: Vec<u8>,
    view: &PixelView<'_>,
    opacity: Option<&PixelView<'_>>,
    profile_len: usize,
    stop: &dyn Stop,
) -> Result<Vec<u8>> {
    let (width, height) = (view.width(), view.height());
    if let Some(opacity) = opacity
        && (opacity.format().layout() != SampleLayout::GRAY8
            || (opacity.width(), opacity.height()) != (width, height))
    {
        return Err(bad_header(
            "ICO opacity requires a matching one-channel U8 view",
        ));
    }
    output.drain(..14);
    output[8..12].copy_from_slice(&(height * 2).to_le_bytes());
    let stride = (width as usize).div_ceil(32) * 4;
    let mask_len = stride * height as usize;
    let xor_end = output.len() - profile_len;
    let before_mask = output.len();
    output
        .try_reserve_exact(mask_len)
        .map_err(|_| at!(BitmapError::OutOfMemory("ICO AND mask".into())))?;
    output.resize(before_mask + mask_len, 0);
    if profile_len > 0 {
        output.copy_within(xor_end..before_mask, xor_end + mask_len);
        output[112..116].copy_from_slice(&((xor_end + mask_len) as u32).to_le_bytes());
    }
    let packed_alpha = match view.format().packing() {
        BitPacking::Bitfields { bits, shifts } if bits[3] != 0 => {
            Some((((1u64 << bits[3]) - 1) << shifts[3]) as u32)
        }
        _ => None,
    };
    for (y, mask) in output[xor_end..xor_end + mask_len]
        .chunks_mut(stride)
        .enumerate()
    {
        stop_check(stop)?;
        mask.fill(0);
        let source_y = height - 1 - y as u32;
        if let Some(opacity) = opacity {
            set_mask(
                mask,
                opacity.row(source_y).iter().copied().take(width as usize),
            )?;
        } else if let Some(alpha) = packed_alpha {
            let stride = view.format().layout().bytes_per_pixel();
            for (x, word) in view
                .row(source_y)
                .chunks_exact(stride)
                .take(width as usize)
                .enumerate()
            {
                let word = match *word {
                    [a, b] => u32::from(u16::from_ne_bytes([a, b])),
                    [a, b, c, d] => u32::from_ne_bytes([a, b, c, d]),
                    _ => unreachable!("bitfield writer accepts U16 and U32"),
                };
                if word & alpha == 0 {
                    mask[x / 8] |= 0x80 >> (x % 8);
                }
            }
        } else if view.format().layout() == SampleLayout::RGBA8
            || view.format().layout() == SampleLayout::BGRA8
        {
            for (x, &alpha) in view
                .row(source_y)
                .iter()
                .skip(3)
                .step_by(4)
                .take(width as usize)
                .enumerate()
            {
                if alpha == 0 {
                    mask[x / 8] |= 0x80 >> (x % 8);
                }
            }
        }
    }
    Ok(output)
}

fn set_mask(output: &mut [u8], opacity: impl Iterator<Item = u8>) -> Result<()> {
    for (x, alpha) in opacity.enumerate() {
        match alpha {
            0 => output[x / 8] |= 0x80 >> (x % 8),
            255 => {}
            _ => return Err(bad_header("ICO opacity must be binary")),
        }
    }
    Ok(())
}

// Packed icon DIBs store twice the logical height for the XOR image and AND
// mask. Present the existing BMP decoder with the XOR plane's real dimensions.
fn decode_bitmap(
    dib: &[u8],
    expected: (u32, u32),
    limits: Option<&Limits>,
    stop: &dyn Stop,
) -> Result<PixelBuf> {
    if dib.len() < 40 {
        return Err(at!(BitmapError::UnexpectedEof));
    }
    let header_len = le32(dib, 0) as usize;
    if !matches!(header_len, 40 | 52 | 56 | 108 | 124) {
        return Err(bad_header("unsupported ICO bitmap information header"));
    }
    if header_len > dib.len() {
        return Err(at!(BitmapError::UnexpectedEof));
    }
    let (width, height) = (le32(dib, 4), le32(dib, 8) as i32);
    let abs_height = height.unsigned_abs();
    if abs_height % 2 != 0 {
        return Err(bad_header("ICO bitmap has an odd stored height"));
    }
    dimensions_match(expected, (width, abs_height / 2), limits)?;
    let rows = expected.1 as usize;
    let width = width as usize;
    let depth = le16(dib, 14) as usize;
    let compression = le32(dib, 16);
    if !matches!(depth, 1 | 2 | 4 | 8 | 16 | 24 | 32)
        || !matches!(compression, 0..=3 | 6)
        || (matches!(compression, 3 | 6) && !matches!(depth, 16 | 32))
    {
        return Err(bad_header("unsupported ICO bitmap depth or compression"));
    }
    let masks = match (header_len, compression) {
        (40, 3) => 12,
        (40, 6) => 16,
        _ => 0,
    };
    let colors = match le32(dib, 32) {
        0 if depth <= 8 => 1 << depth,
        count @ 0..=256 => count as usize,
        _ => return Err(bad_header("ICO bitmap has too many palette entries")),
    };
    let offset = header_len + masks + colors * 4;
    let xor_len = if matches!(compression, 1 | 2) {
        let len = le32(dib, 20) as usize;
        if len == 0 {
            return Err(bad_header("ICO RLE bitmap needs an XOR byte count"));
        }
        len
    } else {
        (width * depth).div_ceil(32) * 4 * rows
    };
    let mask_stride = width.div_ceil(32) * 4;
    let end = offset
        .checked_add(xor_len)
        .ok_or_else(|| bad_header("ICO bitmap size overflow"))?;
    let mask_end = end
        .checked_add(mask_stride * rows)
        .ok_or_else(|| bad_header("ICO mask size overflow"))?;
    let xor = dib
        .get(..end)
        .ok_or_else(|| at!(BitmapError::UnexpectedEof))?;
    let mut mask = dib.get(end..mask_end);

    let profile = if header_len == 124 && le32(dib, 56) == crate::bmp::color::CS_EMBEDDED {
        let start = le32(dib, 112) as usize;
        let len = le32(dib, 116) as usize;
        if start == end {
            mask = None;
        } else if start < mask_end {
            return Err(bad_header(
                "ICO ICC profile overlaps the XOR image or AND mask",
            ));
        }
        if len > crate::bmp::color::MAX_ICC_BYTES {
            return Err(bad_header("invalid ICO bitmap ICC profile range"));
        }
        dib.get(start..)
            .and_then(|rest| rest.get(..len))
            .ok_or_else(|| at!(BitmapError::UnexpectedEof))?
    } else {
        &[]
    };
    let file_size = u32::try_from(end)
        .ok()
        .and_then(|end| end.checked_add(14))
        .and_then(|size| size.checked_add(profile.len() as u32))
        .ok_or_else(|| bad_header("ICO bitmap exceeds 4 GiB"))?;
    check_output_size(file_size as usize, limits)?;
    let mut bmp = Vec::new();
    let mut file_header = [0; 14];
    file_header[..2].copy_from_slice(b"BM");
    file_header[2..6].copy_from_slice(&file_size.to_le_bytes());
    file_header[10..].copy_from_slice(&((offset + 14) as u32).to_le_bytes());
    append(&mut bmp, &file_header)?;
    append(&mut bmp, xor)?;
    if !profile.is_empty() {
        bmp[126..130].copy_from_slice(&(end as u32).to_le_bytes());
        append(&mut bmp, profile)?;
    }
    bmp[22..26].copy_from_slice(&(height / 2).to_le_bytes());
    let mut bitmap_limits = limits.cloned().unwrap_or_default();
    bitmap_limits.max_memory_bytes = Some(max_memory(limits) - u64::from(file_size));
    let pixels = crate::bmp::decode(&bmp, Some(&bitmap_limits), stop)?
        .into_pixel_buf()
        .map_err(buffer_error)?;
    drop(bmp);
    let has_alpha = match pixels.format().layout() {
        SampleLayout::RGBA8 if pixels.format().alpha() == AlphaMode::Straight => {
            compression != 0
                || mask.is_none()
                || (0..expected.1).any(|y| pixels.row(y).iter().skip(3).step_by(4).any(|&a| a != 0))
        }
        SampleLayout::RGBA16 => pixels.format().alpha() == AlphaMode::Straight,
        _ => false,
    };
    if has_alpha {
        return Ok(pixels);
    }
    let mask = mask.ok_or_else(|| at!(BitmapError::UnexpectedEof))?;
    apply_mask(pixels, mask, mask_stride, height > 0, limits, stop)
}

fn apply_mask(
    pixels: PixelBuf,
    mask: &[u8],
    stride: usize,
    bottom_up: bool,
    limits: Option<&Limits>,
    stop: &dyn Stop,
) -> Result<PixelBuf> {
    let (width, height) = (pixels.width(), pixels.height());
    let input = pixels.format().layout();
    let layout = if input == SampleLayout::GRAY8 {
        SampleLayout::GRAYA8
    } else if input == SampleLayout::RGBA16 {
        SampleLayout::RGBA16
    } else {
        SampleLayout::RGBA8
    };
    let input_bpp = input.bytes_per_pixel();
    let bpp = layout.bytes_per_pixel();
    let size = width as usize * height as usize * bpp;
    let profile_bytes = match pixels.format().color() {
        ColorSpace::Icc { profile, .. } => profile.len(),
        _ => 0,
    };
    check_output_size(
        size + width as usize * height as usize * input_bpp + profile_bytes,
        limits,
    )?;
    let mut output = bytemuck::allocation::try_zeroed_vec(size)
        .map_err(|_| at!(BitmapError::OutOfMemory("ICO mask output".into())))?;
    let alpha_bytes = if bpp == 8 { 2 } else { 1 };
    for (y, row) in output.chunks_exact_mut(width as usize * bpp).enumerate() {
        stop_check(stop)?;
        let mask_y = if bottom_up {
            height as usize - 1 - y
        } else {
            y
        };
        let bits = &mask[mask_y * stride..][..stride];
        let src = pixels.row(y as u32).chunks_exact(input_bpp);
        for (x, (src, dst)) in src.zip(row.chunks_exact_mut(bpp)).enumerate() {
            let (color, alpha) = dst.split_at_mut(bpp - alpha_bytes);
            color.copy_from_slice(&src[..color.len()]);
            alpha.fill(if bits[x / 8] & (0x80 >> (x % 8)) == 0 {
                255
            } else {
                0
            });
        }
    }
    let color = match pixels.format().color() {
        ColorSpace::Untagged { .. } => {
            ColorSpace::untagged(layout.channels() as u8, AlphaMode::Straight)
        }
        other => other.clone().with_alpha(AlphaMode::Straight),
    };
    let format = PixelFormat::new(layout, color).map_err(bad_data)?;
    PixelBuf::from_bytes(output, width, height, format).map_err(buffer_error)
}
