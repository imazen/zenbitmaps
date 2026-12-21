//! Windows icons with PNG and classic bitmap entries.

use alloc::vec::Vec;
use whereat::at;
pub use zencodec::SharedPulse;
use zencodec::encode::{EncodeJob as _, Encoder as _, EncoderConfig as _};
use zenpixels::{
    AlphaMode, BitPacking, ColorSpace, PixelBuf, PixelFormat, PixelView, SampleLayout,
};

use crate::decode::buffer_error;
#[cfg(feature = "zencodec")]
use crate::embedded::probe_png;
use crate::embedded::{
    append, bad_data, bad_header, decode_png, dimensions_match, le16, le32, max_memory, stop_check,
};
use crate::limits::check_output_size;
use crate::pixel::{packed_byte_view, validate_opaque_alpha};
use crate::{BitmapError, Limits, Result, Stop, UnsupportedKind};

const DIRECTORY_ENTRY_LEN: usize = 16;
const PNG_SIGNATURE: &[u8; 8] = b"\x89PNG\r\n\x1a\n";

/// Entry encoding format for single-image ICO encoding.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[non_exhaustive]
pub enum IcoEntryFormat {
    /// PNG-compressed RGBA8 entry (default; preserves full color space and alpha).
    #[default]
    Png,
    /// Classic 32-bit Windows DIB entry with an AND mask.
    Bitmap,
}

/// Strategy for choosing one image from a multi-entry ICO directory.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[non_exhaustive]
pub enum IcoEntrySelection {
    /// Select the largest entry by area (`width * height`), breaking ties by
    /// declared bit depth, then PNG over classic DIB, then earliest directory order.
    #[default]
    Largest,
    /// Select the exact zero-based directory index.
    Index(u16),
    /// Select the entry best matching the target dimensions: the smallest entry
    /// at least `width x height` if any exists, otherwise the largest available entry.
    BestFit { width: u32, height: u32 },
}

/// Encoding configuration for single-image ICO files.
///
/// ICO dimensions must be 1 through 256. Default output writes a PNG entry
/// preserving hidden RGB under transparent pixels and active color descriptions.
/// Use [`with_entry_format(IcoEntryFormat::Bitmap)`](Self::with_entry_format)
/// to write a classic 32-bit DIB + AND-mask entry instead.
///
/// For multi-resolution icons or indexed/bitfield/24-bit classic entries, use
/// [`encode`] or [`encode_entries`].
///
/// With the `zencodec` feature enabled, also implements `zencodec::encode::EncoderConfig`.
#[derive(Clone, Debug)]
pub struct IcoEncoderConfig {
    pub(crate) entry_format: IcoEntryFormat,
    pub(crate) limits: Option<Limits>,
    #[cfg(feature = "zencodec")]
    pub(crate) decode_complexity: Option<zencodec::encode::DecodeComplexity>,
}

impl Default for IcoEncoderConfig {
    fn default() -> Self {
        Self::new()
    }
}

impl IcoEncoderConfig {
    /// Create a new ICO encoder config writing a PNG entry by default.
    pub const fn new() -> Self {
        Self {
            entry_format: IcoEntryFormat::Png,
            limits: None,
            #[cfg(feature = "zencodec")]
            decode_complexity: None,
        }
    }

    /// Select PNG or classic 32-bit bitmap entry encoding.
    pub const fn with_entry_format(mut self, format: IcoEntryFormat) -> Self {
        self.entry_format = format;
        self
    }

    /// Configured ICO entry format.
    pub const fn entry_format(&self) -> IcoEntryFormat {
        self.entry_format
    }

    /// Set resource limits applied to encoding operations.
    pub fn with_limits(mut self, limits: Limits) -> Self {
        self.limits = Some(limits);
        self
    }

    /// Configured resource limits, if any.
    pub fn limits(&self) -> Option<&Limits> {
        self.limits.as_ref()
    }

    /// Encode tightly packed 8-bit sRGB straight-alpha RGBA bytes (`4 * width * height`)
    /// into a single-entry ICO file (dimensions 1..=256).
    ///
    /// Rejects zero or oversized dimensions, overflow, short slices, and trailing bytes.
    pub fn encode_rgba8_srgb(
        &self,
        bytes: &[u8],
        width: u32,
        height: u32,
        stop: impl Stop,
    ) -> Result<Vec<u8>> {
        let view = packed_byte_view(bytes, width, height, PixelFormat::RGBA8_SRGB)?;
        encode_with_config(view, self, &stop)
    }
}

/// Decoding configuration for single-image ICO decoding.
///
/// By default selects the largest directory entry ([`IcoEntrySelection::Largest`]).
/// Use [`with_selection`](Self::with_selection) to choose an explicit entry index
/// or best-fit target dimensions. For inspecting and decoding multiple entries
/// from a single ICO source, use [`Ico`] or (with `zencodec`)
/// `IcoCollectionConfig` (with the `zencodec` feature).
///
/// With the `zencodec` feature enabled, also implements `zencodec::decode::DecoderConfig`.
#[derive(Clone, Debug)]
pub struct IcoDecoderConfig {
    pub(crate) selection: IcoEntrySelection,
    pub(crate) limits: Option<Limits>,
}

impl Default for IcoDecoderConfig {
    fn default() -> Self {
        Self::new()
    }
}

impl IcoDecoderConfig {
    /// Create a new ICO decoder config selecting the largest entry by default.
    pub const fn new() -> Self {
        Self {
            selection: IcoEntrySelection::Largest,
            limits: None,
        }
    }

    /// Select which directory entry to decode.
    pub const fn with_selection(mut self, selection: IcoEntrySelection) -> Self {
        self.selection = selection;
        self
    }

    /// Configured entry selection strategy.
    pub const fn selection(&self) -> IcoEntrySelection {
        self.selection
    }

    /// Set resource limits applied to decoding operations.
    pub fn with_limits(mut self, limits: Limits) -> Self {
        self.limits = Some(limits);
        self
    }

    /// Configured resource limits, if any.
    pub fn limits(&self) -> Option<&Limits> {
        self.limits.as_ref()
    }
}

#[cfg(feature = "zencodec")]
pub(crate) struct IcoEntryProbe {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) pixel_format: PixelFormat,
    pub(crate) bit_depth: u8,
    pub(crate) has_alpha: bool,
    pub(crate) entry_count: u16,
    #[allow(dead_code)]
    pub(crate) selected_index: u16,
    #[allow(dead_code)]
    pub(crate) is_png: bool,
}

pub(crate) fn encode_with_config(
    pixels: PixelView<'_>,
    config: &IcoEncoderConfig,
    stop: &dyn Stop,
) -> Result<Vec<u8>> {
    validate_opaque_alpha(&pixels, stop)?;
    if let Some(limits) = &config.limits {
        limits.check(pixels.width(), pixels.height())?;
    }
    let (width, height) = (pixels.width(), pixels.height());
    if !(1..=256).contains(&width) || !(1..=256).contains(&height) {
        return Err(bad_header("ICO dimensions must be 1 through 256"));
    }
    let profile_len = match pixels.format().color() {
        ColorSpace::Icc { profile, .. } => profile.len(),
        _ => 0,
    };
    let min_bytes = estimate_single_ico_min_bytes(width, height, config.entry_format, profile_len);
    crate::limits::check_encode_memory(min_bytes, config.limits.as_ref())?;
    let out = match config.entry_format {
        IcoEntryFormat::Png => {
            stop_check(stop)?;
            let encoded = encode_single_entry_with_limits(
                IcoEntry::Png(pixels),
                config.limits.as_ref(),
                SharedPulse::default(),
            )?;
            stop_check(stop)?;
            encoded
        }
        IcoEntryFormat::Bitmap => {
            let bytes = encode_bitmap(pixels, stop)?;
            wrap_single_ico_with_limits(width, height, 32, 0, &bytes, config.limits.as_ref())?
        }
    };
    Ok(out)
}

pub(crate) fn estimate_single_ico_min_bytes(
    width: u32,
    height: u32,
    format: IcoEntryFormat,
    profile_len: usize,
) -> usize {
    let dir = 6 + DIRECTORY_ENTRY_LEN;
    match format {
        // Minimal PNG ICO carries the encoded PNG buffer live alongside the final ICO file
        // (22-byte ICO header + >=57-byte PNG sig/IHDR/IDAT/IEND).
        IcoEntryFormat::Png => 57 + (dir + 57),
        IcoEntryFormat::Bitmap => {
            let xor = width as usize * height as usize * 4;
            let mask = (width as usize).div_ceil(32) * 4 * height as usize;
            let dib_hdr: usize = if profile_len > 0 { 124 } else { 40 };
            let dib = dib_hdr
                .saturating_add(xor)
                .saturating_add(mask)
                .saturating_add(profile_len);
            // `encode_bitmap` builds a BMP with a 14-byte file header before draining 14 bytes
            // and appending the mask, and that DIB stays live while the final ICO file is built.
            let live_dib = dib.max(
                14usize
                    .saturating_add(dib_hdr)
                    .saturating_add(xor)
                    .saturating_add(profile_len),
            );
            let file = dir.saturating_add(dib);
            live_dib.saturating_add(file)
        }
    }
}

#[cfg(feature = "zencodec")]
pub(crate) fn encode_with_config_pulse(
    pixels: PixelView<'_>,
    config: &IcoEncoderConfig,
    limits: Option<&Limits>,
    pulse: SharedPulse,
) -> Result<Vec<u8>> {
    validate_opaque_alpha(&pixels, &pulse)?;
    if let Some(lim) = limits {
        lim.check(pixels.width(), pixels.height())?;
    }
    let (width, height) = (pixels.width(), pixels.height());
    if !(1..=256).contains(&width) || !(1..=256).contains(&height) {
        return Err(bad_header("ICO dimensions must be 1 through 256"));
    }
    let profile_len = match pixels.format().color() {
        ColorSpace::Icc { profile, .. } => profile.len(),
        _ => 0,
    };
    crate::limits::check_encode_memory(
        estimate_single_ico_min_bytes(width, height, config.entry_format, profile_len),
        limits,
    )?;
    let entry = match config.entry_format {
        IcoEntryFormat::Png => IcoEntry::Png(pixels),
        IcoEntryFormat::Bitmap => IcoEntry::Bitmap(pixels),
    };
    encode_single_entry_with_limits(entry, limits, pulse)
}

fn encode_single_entry_with_limits(
    entry: IcoEntry<'_>,
    limits: Option<&Limits>,
    pulse: SharedPulse,
) -> Result<Vec<u8>> {
    write_entries_with_limits(core::iter::once(entry), 1, limits, pulse)
}

fn wrap_single_ico_with_limits(
    width: u32,
    height: u32,
    depth: u16,
    colors: u8,
    bytes: &Vec<u8>,
    limits: Option<&Limits>,
) -> Result<Vec<u8>> {
    let header_len = 6 + DIRECTORY_ENTRY_LEN;
    let offset = header_len as u32;
    let len = u32::try_from(bytes.len()).map_err(|_| bad_header("ICO entry exceeds 4 GiB"))?;
    let total = offset
        .checked_add(len)
        .ok_or_else(|| bad_header("ICO file exceeds 4 GiB"))? as usize;
    crate::limits::check_encode_memory(bytes.capacity().saturating_add(total), limits)?;
    let mut file = Vec::new();
    file.try_reserve_exact(total)
        .map_err(|_| at!(BitmapError::OutOfMemory("ICO file".into())))?;
    file.resize(header_len, 0);
    file[..4].copy_from_slice(&[0, 0, 1, 0]);
    file[4..6].copy_from_slice(&1u16.to_le_bytes());
    let entry = &mut file[6..6 + DIRECTORY_ENTRY_LEN];
    entry[0] = width as u8;
    entry[1] = height as u8;
    entry[2] = colors;
    entry[4..6].copy_from_slice(&1u16.to_le_bytes());
    entry[6..8].copy_from_slice(&depth.to_le_bytes());
    entry[8..12].copy_from_slice(&len.to_le_bytes());
    entry[12..16].copy_from_slice(&offset.to_le_bytes());
    file.extend_from_slice(bytes);
    Ok(file)
}

pub(crate) fn decode_with_config(
    data: &[u8],
    config: &IcoDecoderConfig,
    stop: &dyn Stop,
) -> Result<PixelBuf> {
    stop_check(stop)?;
    let ico = Ico::parse(data)?;
    let index = ico.select(config.selection)?;
    ico.decode(index, config.limits.as_ref(), stop)
}

#[cfg(feature = "zencodec")]
pub(crate) fn probe_with_config(
    data: &[u8],
    config: &IcoDecoderConfig,
    limits: Option<&Limits>,
    stop: &dyn Stop,
) -> Result<IcoEntryProbe> {
    stop_check(stop)?;
    let ico = Ico::parse(data)?;
    let index = ico.select(config.selection)?;
    ico.probe_entry(index, limits, stop)
}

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

    /// Select one directory entry according to [`IcoEntrySelection`].
    pub fn select(&self, selection: IcoEntrySelection) -> Result<u16> {
        match selection {
            IcoEntrySelection::Index(index) => {
                if index >= self.count {
                    return Err(bad_header("ICO entry index out of range"));
                }
                Ok(index)
            }
            IcoEntrySelection::Largest => {
                let mut best: Option<(u64, u16, bool, u16)> = None;
                for index in 0..self.count {
                    let entry = self.entry(index)?;
                    let (w, h) = self.dimensions(index)?;
                    let area = u64::from(w) * u64::from(h);
                    let start = le32(entry, 12) as usize;
                    let is_png = self.data.get(start..start.saturating_add(8))
                        == Some(PNG_SIGNATURE.as_slice());
                    let declared_bpp = le16(entry, 6);
                    let effective_bpp = if declared_bpp == 0 && is_png {
                        32
                    } else {
                        declared_bpp
                    };
                    let key = (area, effective_bpp, is_png, u16::MAX - index);
                    if best.is_none_or(|b| key > b) {
                        best = Some(key);
                    }
                }
                let (_, _, _, rev_idx) = best.ok_or_else(|| bad_header("empty ICO directory"))?;
                Ok(u16::MAX - rev_idx)
            }
            IcoEntrySelection::BestFit {
                width: target_w,
                height: target_h,
            } => {
                let mut best_covering: Option<(u64, u64, u16, bool, u16)> = None;
                let mut best_fallback: Option<(u64, u64, u16, bool, u16)> = None;
                for index in 0..self.count {
                    let entry = self.entry(index)?;
                    let (w, h) = self.dimensions(index)?;
                    let area = u64::from(w) * u64::from(h);
                    let start = le32(entry, 12) as usize;
                    let is_png = self.data.get(start..start.saturating_add(8))
                        == Some(PNG_SIGNATURE.as_slice());
                    let declared_bpp = le16(entry, 6);
                    let effective_bpp = if declared_bpp == 0 && is_png {
                        32
                    } else {
                        declared_bpp
                    };
                    if w >= target_w && h >= target_h {
                        let excess = u64::from(w - target_w) + u64::from(h - target_h);
                        // Minimize excess, then area; maximize bpp, is_png, earlier index.
                        let key = (
                            u64::MAX - excess,
                            u64::MAX - area,
                            effective_bpp,
                            is_png,
                            u16::MAX - index,
                        );
                        if best_covering.is_none_or(|b| key > b) {
                            best_covering = Some(key);
                        }
                    } else {
                        let overlap = u64::from(w.min(target_w)) * u64::from(h.min(target_h));
                        let key = (overlap, area, effective_bpp, is_png, u16::MAX - index);
                        if best_fallback.is_none_or(|b| key > b) {
                            best_fallback = Some(key);
                        }
                    }
                }
                if let Some((_, _, _, _, rev_idx)) = best_covering {
                    return Ok(u16::MAX - rev_idx);
                }
                let (_, _, _, _, rev_idx) =
                    best_fallback.ok_or_else(|| bad_header("empty ICO directory"))?;
                Ok(u16::MAX - rev_idx)
            }
        }
    }

    pub(crate) fn entry_range(&self, index: u16) -> Result<core::ops::Range<usize>> {
        let entry = self.entry(index)?;
        let start = le32(entry, 12) as usize;
        let len = le32(entry, 8) as usize;
        let end = start
            .checked_add(len)
            .ok_or_else(|| bad_header("ICO entry range overflow"))?;
        if start < 6 + usize::from(self.count) * DIRECTORY_ENTRY_LEN || len == 0 {
            return Err(bad_header("ICO entry overlaps the directory or is empty"));
        }
        if end > self.data.len() {
            return Err(at!(BitmapError::UnexpectedEof));
        }
        Ok(start..end)
    }

    #[cfg(feature = "zencodec")]
    pub(crate) fn probe_entry(
        &self,
        index: u16,
        limits: Option<&Limits>,
        stop: &dyn Stop,
    ) -> Result<IcoEntryProbe> {
        stop_check(stop)?;
        let range = self.entry_range(index)?;
        let payload = &self.data[range];
        let dimensions = self.dimensions(index)?;
        let mut probed = probe_entry_payload(payload, dimensions, limits, stop)?;
        probed.entry_count = self.count;
        probed.selected_index = index;
        Ok(probed)
    }

    /// Decode one image, applying the AND mask for classic entries without
    /// meaningful per-pixel alpha. Screen-invert pixels become transparent
    /// while retaining their XOR color samples.
    pub fn decode(&self, index: u16, limits: Option<&Limits>, stop: impl Stop) -> Result<PixelBuf> {
        stop_check(&stop)?;
        let range = self.entry_range(index)?;
        let payload = &self.data[range];
        let dimensions = self.dimensions(index)?;
        decode_entry_payload(payload, dimensions, limits, &stop)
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
    write_entries_with_limits(images, count, None, pulse)
}

fn write_entries_with_limits<'a>(
    images: impl Iterator<Item = IcoEntry<'a>>,
    count: usize,
    limits: Option<&Limits>,
    pulse: SharedPulse,
) -> Result<Vec<u8>> {
    stop_check(&pulse)?;
    let count = u16::try_from(count).map_err(|_| bad_header("too many ICO entries"))?;
    if count == 0 {
        return Err(bad_header("empty ICO directory"));
    }
    let header_len = 6 + usize::from(count) * DIRECTORY_ENTRY_LEN;
    crate::limits::check_encode_memory(header_len, limits)?;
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
        validate_opaque_alpha(view, &pulse)?;
        match &image {
            IcoEntry::Indexed {
                palette, opacity, ..
            } => {
                validate_opaque_alpha(palette, &pulse)?;
                if let Some(op) = opacity {
                    validate_opaque_alpha(op, &pulse)?;
                }
            }
            IcoEntry::Bitfields { opacity, .. } | IcoEntry::Rgb24 { opacity, .. } => {
                if let Some(op) = opacity {
                    validate_opaque_alpha(op, &pulse)?;
                }
            }
            IcoEntry::Bitmap(_) | IcoEntry::Png(_) => {}
        }
        let (width, height) = (view.width(), view.height());
        if !(1..=256).contains(&width) || !(1..=256).contains(&height) {
            return Err(bad_header("ICO dimensions must be 1 through 256"));
        }
        let (bytes, depth, colors) =
            encode_entry_with_limits(image, file.capacity(), limits, pulse.clone())?;
        let offset = u32::try_from(file.len()).map_err(|_| bad_header("ICO file exceeds 4 GiB"))?;
        let len = u32::try_from(bytes.len()).map_err(|_| bad_header("ICO entry exceeds 4 GiB"))?;
        let new_file_len = offset
            .checked_add(len)
            .ok_or_else(|| bad_header("ICO file exceeds 4 GiB"))?
            as usize;
        crate::limits::check_encode_memory(bytes.capacity().saturating_add(new_file_len), limits)?;
        let start = 6 + index * DIRECTORY_ENTRY_LEN;
        let entry = &mut file[start..start + DIRECTORY_ENTRY_LEN];
        entry[0] = width as u8;
        entry[1] = height as u8;
        entry[2] = colors;
        entry[4..6].copy_from_slice(&1u16.to_le_bytes());
        entry[6..8].copy_from_slice(&depth.to_le_bytes());
        entry[8..12].copy_from_slice(&len.to_le_bytes());
        entry[12..16].copy_from_slice(&offset.to_le_bytes());
        if limits.and_then(|l| l.max_memory_bytes).is_some() {
            file.try_reserve_exact(bytes.len())
                .map_err(|_| at!(BitmapError::OutOfMemory("ICO entry append".into())))?;
        }
        append(&mut file, &bytes)?;
    }
    Ok(file)
}

fn encode_entry_with_limits(
    image: IcoEntry<'_>,
    live_file_bytes: usize,
    limits: Option<&Limits>,
    pulse: SharedPulse,
) -> Result<(Vec<u8>, u16, u8)> {
    use crate::{BmpIndexEncoding, BmpRasterOptions, PixelLayout};
    let options = BmpRasterOptions::new();
    let (bitmap, view, opacity, colors) = match image {
        IcoEntry::Bitmap(view) => {
            return Ok((encode_bitmap(view, &pulse)?, 32, 0));
        }
        IcoEntry::Png(view) => {
            return Ok((
                encode_png_with_limits(view, live_file_bytes, limits, pulse)?,
                32,
                0,
            ));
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

fn encode_png_with_limits(
    view: PixelView<'_>,
    live_file_bytes: usize,
    limits: Option<&Limits>,
    pulse: SharedPulse,
) -> Result<Vec<u8>> {
    if view.format().layout() != SampleLayout::RGBA8
        || !matches!(
            view.format().alpha(),
            AlphaMode::Straight | AlphaMode::Opaque
        )
    {
        return Err(at!(BitmapError::UnsupportedVariant(
            UnsupportedKind::Feature,
            "ICO PNG encoding requires straight RGBA8".into(),
        )));
    }
    let map_png_err = |error: whereat::At<zencodec::CodecError>| {
        if let Some(zenpng::PngError::Stopped(reason)) = zencodec::errors::find_cause(&error) {
            at!(BitmapError::from(*reason))
        } else if let Some(limit) = zencodec::errors::find_cause::<zencodec::LimitExceeded>(&error)
        {
            at!(BitmapError::LimitExceeded(alloc::format!("{limit}")))
        } else {
            bad_data(error)
        }
    };
    let png_limits = |extra_live: usize| -> Result<Option<zencodec::ResourceLimits>> {
        let Some(max) = limits.and_then(|l| l.max_memory_bytes) else {
            return Ok(None);
        };
        let used = live_file_bytes.saturating_add(extra_live) as u64;
        let Some(rem) = max.checked_sub(used) else {
            return Err(at!(BitmapError::LimitExceeded(alloc::format!(
                "ICO PNG encode memory {used} bytes exceeds memory limit {max}"
            ))));
        };
        Ok(Some(zencodec::ResourceLimits::none().with_max_memory(rem)))
    };
    let straight_format;
    let view = if view.format().alpha() == AlphaMode::Opaque {
        let frame_bytes = view.width() as usize * view.height() as usize * 4;
        let rl = png_limits(frame_bytes)?;
        straight_format = view
            .format()
            .clone()
            .with_alpha(AlphaMode::Straight)
            .map_err(bad_data)?;
        let bytes = view.to_contiguous_bytes().map_err(buffer_error)?;
        let owned = PixelBuf::from_bytes(
            bytes.into_owned(),
            view.width(),
            view.height(),
            straight_format,
        )
        .map_err(buffer_error)?;
        let mut job = zenpng::PngEncoderConfig::new()
            .with_preserve_transparent_rgb(true)
            .with_downcast(zenpng::DowncastFlags::none())
            .with_max_threads(1)
            .job()
            .with_pulse(pulse);
        if let Some(rl) = rl {
            job = job.with_limits(rl);
        }
        let output = job
            .encoder()
            .and_then(|encoder| encoder.encode(owned.as_view()))
            .map_err(map_png_err)?;
        return Ok(output.into_vec());
    } else {
        view
    };
    let rl = png_limits(0)?;
    let mut job = zenpng::PngEncoderConfig::new()
        .with_preserve_transparent_rgb(true)
        .with_downcast(zenpng::DowncastFlags::none())
        .with_max_threads(1)
        .job()
        .with_pulse(pulse);
    if let Some(rl) = rl {
        job = job.with_limits(rl);
    }
    let output = job
        .encoder()
        .and_then(|encoder| encoder.encode(view))
        .map_err(map_png_err)?;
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
    if !matches!(format.alpha(), AlphaMode::Straight | AlphaMode::Opaque) {
        return Err(reject());
    }
    let profile = match format.color() {
        ColorSpace::Icc {
            profile, intent, ..
        } => Some(EmbeddedProfile::new(profile, *intent).ok_or_else(reject)?),
        color if color.clone().with_alpha(AlphaMode::None) == ColorSpace::SRGB => None,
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

pub(crate) fn decode_entry_payload(
    payload: &[u8],
    dimensions: (u32, u32),
    limits: Option<&Limits>,
    stop: &dyn Stop,
) -> Result<PixelBuf> {
    if payload.starts_with(PNG_SIGNATURE) {
        decode_png(payload, dimensions, limits, stop)
    } else {
        decode_bitmap(payload, dimensions, limits, stop)
    }
}

#[cfg(feature = "zencodec")]
pub(crate) fn probe_entry_payload(
    payload: &[u8],
    expected: (u32, u32),
    limits: Option<&Limits>,
    stop: &dyn Stop,
) -> Result<IcoEntryProbe> {
    if payload.starts_with(PNG_SIGNATURE) {
        let png = probe_png(payload, expected, limits, stop)?;
        return Ok(IcoEntryProbe {
            width: png.width,
            height: png.height,
            pixel_format: png.pixel_format,
            bit_depth: png.bit_depth,
            has_alpha: png.has_alpha,
            entry_count: 1,
            selected_index: 0,
            is_png: true,
        });
    }
    probe_bitmap_payload(payload, expected, limits, stop)
}

#[cfg(feature = "zencodec")]
fn probe_bitmap_payload(
    dib: &[u8],
    expected: (u32, u32),
    limits: Option<&Limits>,
    stop: &dyn Stop,
) -> Result<IcoEntryProbe> {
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
    let width_usize = width as usize;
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
        (width_usize * depth).div_ceil(32) * 4 * rows
    };
    let mask_stride = width_usize.div_ceil(32) * 4;
    let end = offset
        .checked_add(xor_len)
        .ok_or_else(|| bad_header("ICO bitmap size overflow"))?;
    let mask_end = end
        .checked_add(mask_stride * rows)
        .ok_or_else(|| bad_header("ICO mask size overflow"))?;
    if dib.len() < end {
        return Err(at!(BitmapError::UnexpectedEof));
    }
    let mut has_mask = dib.len() >= mask_end;
    let profile = if header_len == 124 && le32(dib, 56) == crate::bmp::color::CS_EMBEDDED {
        let start = le32(dib, 112) as usize;
        let len = le32(dib, 116) as usize;
        if start == end {
            has_mask = false;
        } else if start < mask_end {
            return Err(bad_header(
                "ICO ICC profile overlaps the XOR image or AND mask",
            ));
        }
        if len > crate::bmp::color::MAX_ICC_BYTES {
            return Err(bad_header("invalid ICO bitmap ICC profile range"));
        }
        let prof = dib
            .get(start..)
            .and_then(|rest| rest.get(..len))
            .ok_or_else(|| at!(BitmapError::UnexpectedEof))?;
        check_output_size(prof.len(), limits)?;
        prof
    } else {
        &[]
    };

    // Validate total wrapper + decoded buffer memory budget BEFORE copying XOR
    // bytes, matching `decode_bitmap`'s live wrapper + raster accounting so
    // `output_info` and `decode` agree on exact memory caps.
    let prefix_len = 14 + offset;
    let file_size = u32::try_from(end)
        .ok()
        .and_then(|e| e.checked_add(14))
        .and_then(|s| s.checked_add(profile.len() as u32))
        .ok_or_else(|| bad_header("ICO bitmap exceeds 4 GiB"))?;
    check_output_size(file_size as usize, limits)?;
    let mut hdr_bmp = Vec::new();
    let mut file_header = [0; 14];
    file_header[..2].copy_from_slice(b"BM");
    file_header[2..6].copy_from_slice(&file_size.to_le_bytes());
    file_header[10..].copy_from_slice(&(prefix_len as u32).to_le_bytes());
    append(&mut hdr_bmp, &file_header)?;
    append(&mut hdr_bmp, &dib[..end])?;
    if !profile.is_empty() {
        let profile_off = u32::try_from(end).map_err(|_| bad_header("ICO bitmap exceeds 4 GiB"))?;
        hdr_bmp[14 + 112..14 + 116].copy_from_slice(&profile_off.to_le_bytes());
        append(&mut hdr_bmp, profile)?;
    }
    hdr_bmp[22..26].copy_from_slice(&(height / 2).to_le_bytes());

    let bmp_hdr = crate::bmp::decode::parse_bmp_header_with_stop(&hdr_bmp, u64::MAX, stop)?;
    // Mirror `decode_bitmap`: invoke the exact BMP limit check with the live
    // wrapper (`file_size`) deducted, so retained ICC profile bytes and BMP
    // decode workspace match `decode_bitmap` to the byte.
    let mut bitmap_limits = limits.cloned().unwrap_or_default();
    bitmap_limits.max_memory_bytes = Some(max_memory(limits).saturating_sub(u64::from(file_size)));
    crate::bmp::check_limits(
        Some(&bitmap_limits),
        &bmp_hdr,
        bmp_hdr
            .color
            .profile(&hdr_bmp, bmp_hdr.layout)
            .map_or(0, <[u8]>::len),
    )?;
    let raw_raster_bytes = (expected.0 as usize)
        .checked_mul(expected.1 as usize)
        .and_then(|px| px.checked_mul(bmp_hdr.layout.bytes_per_pixel()))
        .ok_or_else(|| {
            at!(BitmapError::DimensionsTooLarge {
                width: expected.0,
                height: expected.1,
            })
        })?;
    let raw_format = if !profile.is_empty() {
        let gray = bmp_hdr.layout == crate::pixel::PixelLayout::Gray8;
        let signature = if gray { b"GRAY" } else { b"RGB " };
        let validated = crate::bmp::color::validated_profile(profile, signature);
        let alpha = if bmp_hdr.has_alpha {
            AlphaMode::Straight
        } else {
            AlphaMode::None
        };
        if let Some(icc) = validated {
            let intent = crate::bmp::color::windows_intent(le32(dib, 108))
                .unwrap_or_else(|| crate::bmp::color::icc_intent(icc));
            let color = ColorSpace::icc(
                alloc::sync::Arc::from(icc),
                if gray { 1 } else { 3 },
                alpha,
                intent,
            );
            PixelFormat::new(bmp_hdr.layout.default_format().layout(), color).map_err(bad_data)?
        } else {
            let color = ColorSpace::untagged(
                bmp_hdr.layout.default_format().layout().channels() as u8,
                alpha,
            );
            PixelFormat::new(bmp_hdr.layout.default_format().layout(), color).map_err(bad_data)?
        }
    } else {
        bmp_hdr
            .color
            .format(&hdr_bmp, bmp_hdr.layout, bmp_hdr.has_alpha)
    };

    let input_layout = raw_format.layout();
    let needs_mask = match input_layout {
        SampleLayout::RGBA8 if raw_format.alpha() == AlphaMode::Straight => false,
        SampleLayout::RGBA16 if raw_format.alpha() == AlphaMode::Straight => false,
        _ => true,
    };
    if needs_mask && !has_mask {
        return Err(at!(BitmapError::UnexpectedEof));
    }
    let out_layout = if needs_mask {
        if input_layout == SampleLayout::GRAY8 {
            SampleLayout::GRAYA8
        } else if input_layout == SampleLayout::RGBA16 {
            SampleLayout::RGBA16
        } else {
            SampleLayout::RGBA8
        }
    } else {
        input_layout
    };
    let out_color = if needs_mask {
        match raw_format.color() {
            ColorSpace::Untagged { .. } => {
                ColorSpace::untagged(out_layout.channels() as u8, AlphaMode::Straight)
            }
            other => other.clone().with_alpha(AlphaMode::Straight),
        }
    } else {
        raw_format.color().clone()
    };
    let pixel_format = PixelFormat::new(out_layout, out_color).map_err(bad_data)?;
    if let Some(lim) = limits {
        let out_bytes = (expected.0 as usize)
            .checked_mul(expected.1 as usize)
            .and_then(|px| px.checked_mul(pixel_format.layout().bytes_per_pixel()))
            .and_then(|bytes| bytes.checked_add(profile.len()))
            .ok_or_else(|| {
                at!(BitmapError::DimensionsTooLarge {
                    width: expected.0,
                    height: expected.1,
                })
            })?;
        // Mirror `apply_mask` when the AND mask allocates a second raster alongside `pixels`.
        let mask_peak = if needs_mask {
            out_bytes.checked_add(raw_raster_bytes).ok_or_else(|| {
                at!(BitmapError::DimensionsTooLarge {
                    width: expected.0,
                    height: expected.1,
                })
            })?
        } else {
            out_bytes
        };
        check_output_size(mask_peak, Some(lim))?;
    }
    let bit_depth = if out_layout == SampleLayout::RGBA16 {
        16
    } else {
        8
    };
    Ok(IcoEntryProbe {
        width: expected.0,
        height: expected.1,
        pixel_format,
        bit_depth,
        has_alpha: true,
        entry_count: 1,
        selected_index: 0,
        is_png: false,
    })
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
