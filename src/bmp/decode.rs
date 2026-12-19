//! Full BMP decoder supporting all standard bit depths, RLE, and bitfields.
//!
//! Forked from zune-bmp 0.5.2 by Caleb Etemesi (MIT/Apache-2.0/Zlib).
//! Adapted: ZReader → &[u8] cursor, DecoderOptions → Option<&Limits>,
//! BmpDecoderErrors → BitmapError, log removed, stop.check() added.

use alloc::vec;
use alloc::vec::Vec;

use enough::Stop;

use super::utils::{bitfield_to_u16, expand_bits_to_byte, shift_signed};
use crate::alloc_util::{self, AllocPref};
use crate::error::{BitmapError, UnsupportedKind};
use crate::pixel::PixelLayout;
use whereat::at;

// ── Permissiveness ──────────────────────────────────────────────────

/// Controls how strictly the BMP decoder validates input.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BmpPermissiveness {
    /// Reject files that violate the BMP spec even in non-critical ways.
    /// Validates: planes == 1, file size matches, palette count, DPI
    /// values, image data size field, no RLE + top-down.
    Strict,

    /// Default behavior. Accept common spec deviations that don't
    /// affect correct pixel decoding (bad file size, bad DPI,
    /// bad image data size field). Reject: planes != 1,
    /// RLE + top-down, oversized palette, out-of-range palette indices.
    #[default]
    Standard,

    /// Accept as much as possible. Zero-pad truncated files,
    /// clamp RLE row overflows, accept unknown compression
    /// (zero-fill output), ignore planes/palette/topdown checks.
    Permissive,
}

/// Sizes ending at a complete OS/2 2.x field and distinct from Windows headers.
pub(crate) const fn is_short_os2_header(size: u32) -> bool {
    matches!(size, 16 | 20 | 24 | 28 | 32 | 36 | 42 | 44 | 46 | 48 | 60)
}

// ── Compression enum ────────────────────────────────────────────────

#[derive(Debug, Eq, PartialEq, Copy, Clone)]
enum BmpCompression {
    Rgb,
    Rle8,
    Rle4,
    Rle24,
    Huffman,
    Bitfields,
    /// Unknown compression type (only used in Permissive mode).
    Unknown(u32),
}

impl BmpCompression {
    fn from_u32(num: u32, permissive: bool) -> Option<Self> {
        match num {
            0 => Some(Self::Rgb),
            1 => Some(Self::Rle8),
            2 => Some(Self::Rle4),
            3 | 6 => Some(Self::Bitfields), // 6 = BI_ALPHABITFIELDS
            other if permissive => Some(Self::Unknown(other)),
            _ => None,
        }
    }
}

// ── Pixel format enum ───────────────────────────────────────────────

#[derive(Copy, Clone, Eq, PartialEq, Debug)]
enum BmpPixelFormat {
    None,
    Rgba,
    Pal8,
    Gray8,
    Rgb,
    /// RGBA, 16 bits per channel: bitfield masks wider than 8 bits.
    Rgba16,
}

impl BmpPixelFormat {
    /// Output bytes per pixel.
    fn bytes_per_pixel(self) -> usize {
        match self {
            Self::None => 0,
            Self::Rgba16 => 8,
            Self::Rgba => 4,
            Self::Pal8 | Self::Rgb => 3,
            Self::Gray8 => 1,
        }
    }
}

// ── Palette entry ───────────────────────────────────────────────────

#[derive(Clone, Copy, Default, Debug)]
struct PaletteEntry {
    red: u8,
    green: u8,
    blue: u8,
    alpha: u8,
}

// ── Cursor for reading from &[u8] ───────────────────────────────────

struct Cursor<'a> {
    data: &'a [u8],
    pos: usize,
    /// When true, reads beyond EOF return zeros instead of errors.
    permissive: bool,
}

impl<'a> Cursor<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            pos: 0,
            permissive: false,
        }
    }

    fn eof(&self) -> bool {
        self.pos >= self.data.len()
    }

    fn set_position(&mut self, pos: usize) -> crate::Result<()> {
        if pos > self.data.len() {
            if self.permissive {
                self.pos = self.data.len();
                return Ok(());
            }
            return Err(at!(BitmapError::UnexpectedEof));
        }
        self.pos = pos;
        Ok(())
    }

    fn skip(&mut self, n: usize) -> crate::Result<()> {
        let new_pos = self
            .pos
            .checked_add(n)
            .ok_or_else(|| at!(BitmapError::UnexpectedEof))?;
        if new_pos > self.data.len() {
            if self.permissive {
                self.pos = self.data.len();
                return Ok(());
            }
            return Err(at!(BitmapError::UnexpectedEof));
        }
        self.pos = new_pos;
        Ok(())
    }

    fn read_u8(&mut self) -> u8 {
        if self.pos < self.data.len() {
            let b = self.data[self.pos];
            self.pos += 1;
            b
        } else {
            0
        }
    }

    fn read_u8_err(&mut self) -> crate::Result<u8> {
        if self.pos < self.data.len() {
            let b = self.data[self.pos];
            self.pos += 1;
            Ok(b)
        } else {
            Err(at!(BitmapError::UnexpectedEof))
        }
    }

    fn get_u16_le_err(&mut self) -> crate::Result<u16> {
        if self.pos + 2 > self.data.len() {
            return Err(at!(BitmapError::UnexpectedEof));
        }
        let val = u16::from_le_bytes([self.data[self.pos], self.data[self.pos + 1]]);
        self.pos += 2;
        Ok(val)
    }

    fn get_u16_be(&mut self) -> u16 {
        if self.pos + 2 > self.data.len() {
            return 0;
        }
        let val = u16::from_be_bytes([self.data[self.pos], self.data[self.pos + 1]]);
        self.pos += 2;
        val
    }

    fn get_u32_le_err(&mut self) -> crate::Result<u32> {
        if self.pos + 4 > self.data.len() {
            return Err(at!(BitmapError::UnexpectedEof));
        }
        let val = u32::from_le_bytes([
            self.data[self.pos],
            self.data[self.pos + 1],
            self.data[self.pos + 2],
            self.data[self.pos + 3],
        ]);
        self.pos += 4;
        Ok(val)
    }

    fn get_u32_le(&mut self) -> u32 {
        self.get_u32_le_err().unwrap_or(0)
    }

    fn read_fixed_bytes<const N: usize>(&mut self) -> crate::Result<[u8; N]> {
        if self.pos + N > self.data.len() {
            if self.permissive {
                let mut buf = [0u8; N];
                let available = self.data.len().saturating_sub(self.pos);
                buf[..available].copy_from_slice(&self.data[self.pos..self.pos + available]);
                self.pos = self.data.len();
                return Ok(buf);
            }
            return Err(at!(BitmapError::UnexpectedEof));
        }
        let mut buf = [0u8; N];
        buf.copy_from_slice(&self.data[self.pos..self.pos + N]);
        self.pos += N;
        Ok(buf)
    }

    fn read_fixed_bytes_or_zero<const N: usize>(&mut self) -> [u8; N] {
        self.read_fixed_bytes().unwrap_or([0u8; N])
    }

    fn read_exact_bytes(&mut self, buf: &mut [u8]) -> crate::Result<()> {
        let n = buf.len();
        if self.pos + n > self.data.len() {
            if self.permissive {
                let available = self.data.len().saturating_sub(self.pos);
                buf[..available].copy_from_slice(&self.data[self.pos..self.pos + available]);
                buf[available..].fill(0);
                self.pos = self.data.len();
                return Ok(());
            }
            return Err(at!(BitmapError::UnexpectedEof));
        }
        buf.copy_from_slice(&self.data[self.pos..self.pos + n]);
        self.pos += n;
        Ok(())
    }
}

// ── Parsed BMP header info ──────────────────────────────────────────

#[derive(Debug)]
pub(crate) struct BmpHeader {
    pub width: u32,
    pub height: u32,
    pub layout: PixelLayout,
    pub color: super::color::BmpColor,
    pub decode_workspace: usize,
    /// Whether the decoded output carries a real alpha channel. An Rgba16
    /// decode without an alpha mask is opaque.
    #[cfg_attr(not(feature = "zencodec"), allow(dead_code))]
    pub has_alpha: bool,
    /// Bits per pixel as declared in the BMP header.
    #[cfg_attr(not(feature = "zencodec"), allow(dead_code))]
    #[cfg(feature = "zencodec")]
    pub bit_depth: u8,
    pub x_pels_per_meter: u32,
    pub y_pels_per_meter: u32,
    /// Color table entries (BGRA order, up to 256 entries).
    /// Only present for indexed-color BMPs (1/2/4/8-bit).
    pub color_table: Option<alloc::vec::Vec<[u8; 4]>>,
}

// ── Public header parsing (for probe) ───────────────────────────────

/// Parse a BMP header to extract dimensions and pixel format.
/// This is the header-only fast path for probing.
/// Parse the BMP header, returning the decoded geometry/format metadata.
///
/// `max_pixels` is the effective pixel-count ceiling enforced on the declared
/// dimensions (pass `u64::MAX` for metadata-only probing that must not reject
/// on size; the decode path passes the caller's resolved [`crate::Limits`]).
pub(crate) fn parse_bmp_header(data: &[u8], max_pixels: u64) -> crate::Result<BmpHeader> {
    parse_bmp_header_with_stop(data, max_pixels, &enough::Unstoppable)
}

pub(crate) fn parse_bmp_header_with_stop(
    data: &[u8],
    max_pixels: u64,
    stop: &dyn Stop,
) -> crate::Result<BmpHeader> {
    // Header probing uses Permissive to avoid rejecting files before
    // the caller has chosen a permissiveness level. No output buffer is
    // allocated here, so the alloc preference is irrelevant — pass the default.
    let mut dec = BmpDecoderState::new(
        data,
        BmpPermissiveness::Permissive,
        max_pixels,
        AllocPref::CodecDefault,
    );
    dec.decode_headers()?;
    dec.to_header(true, stop)
}

/// What the header parse established, for the inventory walker.
#[cfg(feature = "inventory")]
pub(crate) struct HeaderTrace {
    /// Where the decoder starts reading pixel data
    /// (`max(bfOffBits, position after the header fields and palette)`).
    pub pixel_start: usize,
    /// Colour table entries the decoder read, `None` for non-paletted images.
    pub palette_entries: Option<usize>,
}

/// Run the header parse only and report what the decoder established.
///
/// The inventory walker uses this as ground truth for the pixel start and the
/// colour table, so the structural map follows the decoder even where its header
/// parsing overreads (52/56/64-byte info headers).
#[cfg(feature = "inventory")]
pub(crate) fn header_trace(
    data: &[u8],
    permissiveness: BmpPermissiveness,
) -> crate::Result<HeaderTrace> {
    let mut dec = BmpDecoderState::new(data, permissiveness, u64::MAX, AllocPref::CodecDefault);
    dec.decode_headers()?;
    Ok(HeaderTrace {
        pixel_start: dec.bytes.pos,
        palette_entries: (dec.pix_fmt == BmpPixelFormat::Pal8).then_some(dec.palette_numbers),
    })
}

// ── Full decode ─────────────────────────────────────────────────────

/// Decode BMP pixel data (RGB/RGBA output) along with its parsed header.
///
/// `max_pixels` is the effective pixel-count ceiling (already resolved against
/// the caller's [`crate::Limits`], defaulting to
/// [`crate::limits::DEFAULT_MAX_PIXELS`]); pass `u64::MAX` to opt out.
pub(crate) fn decode_bmp_pixels_with_header(
    data: &[u8],
    permissiveness: BmpPermissiveness,
    max_pixels: u64,
    alloc_pref: AllocPref,
    stop: &dyn Stop,
) -> crate::Result<(Vec<u8>, BmpHeader)> {
    let mut dec = BmpDecoderState::new(data, permissiveness, max_pixels, alloc_pref);
    dec.decode_headers()?;
    let header = dec.to_header(false, stop)?;

    // Output buffer sized from the (untrusted) header dimensions → default
    // fallible.
    let output_size = dec.output_buf_size()?;
    let mut buf = alloc_util::alloc_zeroed(alloc_pref, true, output_size)?;

    stop.check().map_err(|r| at!(BitmapError::from(r)))?;
    dec.bound_rle_to_pixel_data(&header);
    dec.decode_into::<false>(&mut buf, stop)?;

    Ok((buf, header))
}

/// Decode BMP pixel data in native byte order (BGR/BGRA).
///
/// `max_pixels` is the effective pixel-count ceiling (already resolved against
/// the caller's [`crate::Limits`], defaulting to
/// [`crate::limits::DEFAULT_MAX_PIXELS`]); pass `u64::MAX` to opt out.
pub(crate) fn decode_bmp_pixels_native(
    data: &[u8],
    permissiveness: BmpPermissiveness,
    max_pixels: u64,
    alloc_pref: AllocPref,
    stop: &dyn Stop,
) -> crate::Result<(Vec<u8>, BmpHeader)> {
    let mut dec = BmpDecoderState::new(data, permissiveness, max_pixels, alloc_pref);
    dec.decode_headers()?;
    let mut header = dec.to_header(false, stop)?;

    // Output buffer sized from the (untrusted) header dimensions → default
    // fallible.
    let output_size = dec.output_buf_size()?;
    let mut buf = alloc_util::alloc_zeroed(alloc_pref, true, output_size)?;

    stop.check().map_err(|r| at!(BitmapError::from(r)))?;
    dec.bound_rle_to_pixel_data(&header);
    dec.decode_into::<true>(&mut buf, stop)?;

    header.layout = match dec.pix_fmt {
        BmpPixelFormat::Rgba => PixelLayout::Bgra8,
        BmpPixelFormat::Rgba16 => PixelLayout::Rgba16,
        BmpPixelFormat::Rgb | BmpPixelFormat::Pal8 => PixelLayout::Bgr8,
        BmpPixelFormat::Gray8 => PixelLayout::Gray8,
        BmpPixelFormat::None => {
            return Err(at!(BitmapError::UnsupportedVariant(
                UnsupportedKind::Feature,
                "unsupported BMP pixel format".into(),
            )));
        }
    };

    Ok((buf, header))
}

// ── Internal decoder state ──────────────────────────────────────────

struct BmpDecoderState<'a> {
    bytes: Cursor<'a>,
    width: usize,
    height: usize,
    flip_vertically: bool,
    rgb_bitfields: [u32; 4],
    decoded_headers: bool,
    pix_fmt: BmpPixelFormat,
    comp: BmpCompression,
    ihsize: u32,
    hsize: u32,
    palette: [PaletteEntry; 256],
    depth: u16,
    is_alpha: bool,
    palette_numbers: usize,
    image_in_bgra: bool,
    permissiveness: BmpPermissiveness,
    /// Horizontal pixels per meter from the DIB header (0 if not present).
    x_pels_per_meter: u32,
    /// Vertical pixels per meter from the DIB header (0 if not present).
    y_pels_per_meter: u32,
    /// Effective pixel-count ceiling, already resolved against the caller's
    /// [`crate::Limits`] (or [`crate::limits::DEFAULT_MAX_PIXELS`] when none
    /// was supplied). Checked in `decode_headers` immediately after the
    /// dimensions are parsed, *before* the byte-availability heuristic — so an
    /// over-cap header is rejected with a `LimitExceeded("pixel count …")`
    /// resource error rather than masked by a downstream truncation error.
    /// `u64::MAX` opts out (header-probe path uses this).
    max_pixels: u64,
    /// Allocation-fallibility preference for the RLE-decompressed output buffer
    /// (the only buffer this state allocates from untrusted-derived sizes).
    alloc_pref: AllocPref,
}

impl<'a> BmpDecoderState<'a> {
    /// Hard cap on output buffer size (1 GiB). Prevents OOM from
    /// pathological headers like 3M×2M. Callers can set lower limits
    /// via the `Limits` API. This limit is independent of system memory.
    const MAX_OUTPUT_BYTES: usize = 1024 * 1024 * 1024;

    fn new(
        data: &'a [u8],
        permissiveness: BmpPermissiveness,
        max_pixels: u64,
        alloc_pref: AllocPref,
    ) -> Self {
        let mut cursor = Cursor::new(data);
        cursor.permissive = permissiveness == BmpPermissiveness::Permissive;
        Self {
            bytes: cursor,
            width: 0,
            height: 0,
            flip_vertically: false,
            rgb_bitfields: [0; 4],
            decoded_headers: false,
            pix_fmt: BmpPixelFormat::None,
            comp: BmpCompression::Rgb,
            ihsize: 0,
            hsize: 0,
            palette: [PaletteEntry::default(); 256],
            depth: 0,
            is_alpha: false,
            palette_numbers: 0,
            image_in_bgra: false,
            permissiveness,
            x_pels_per_meter: 0,
            y_pels_per_meter: 0,
            max_pixels,
            alloc_pref,
        }
    }

    fn to_header(&self, include_palette: bool, stop: &dyn Stop) -> crate::Result<BmpHeader> {
        let layout = match self.pix_fmt {
            BmpPixelFormat::Rgba => PixelLayout::Rgba8,
            BmpPixelFormat::Rgba16 => PixelLayout::Rgba16,
            BmpPixelFormat::Rgb | BmpPixelFormat::Pal8 => PixelLayout::Rgb8,
            BmpPixelFormat::Gray8 => PixelLayout::Gray8,
            BmpPixelFormat::None => {
                return Err(at!(BitmapError::UnsupportedVariant(
                    UnsupportedKind::Feature,
                    "unsupported BMP pixel format".into(),
                )));
            }
        };

        let color_table = if include_palette
            && self.pix_fmt == BmpPixelFormat::Pal8
            && self.palette_numbers > 0
        {
            let mut table = alloc::vec::Vec::with_capacity(self.palette_numbers);
            for e in self.palette.iter().take(self.palette_numbers) {
                table.push([e.blue, e.green, e.red, e.alpha]);
            }
            Some(table)
        } else {
            None
        };

        let has_alpha = match self.pix_fmt {
            BmpPixelFormat::Rgba | BmpPixelFormat::Rgba16
                if self.comp == BmpCompression::Bitfields =>
            {
                self.rgb_bitfields[3] != 0
            }
            BmpPixelFormat::Rgba => true,
            _ => false,
        };
        #[cfg(feature = "zencodec")]
        let bit_depth = match self.comp {
            BmpCompression::Bitfields => self.rgb_bitfields[..3]
                .iter()
                .map(|mask| mask.count_ones() as u8)
                .max()
                .filter(|&bits| bits > 0)
                .unwrap_or(8),
            BmpCompression::Rgb if self.depth == 16 => 5,
            _ => 8,
        };

        let pixel_end = if self.ihsize == 124 {
            self.pixel_end(stop)?
        } else {
            None
        };
        Ok(BmpHeader {
            width: self.width as u32,
            height: self.height as u32,
            layout,
            color: super::color::BmpColor::parse(self.bytes.data, self.ihsize, pixel_end),
            decode_workspace: if self.comp == BmpCompression::Huffman {
                super::huffman::decode_workspace(self.width as u32)
            } else {
                0
            },
            has_alpha,
            #[cfg(feature = "zencodec")]
            bit_depth,
            x_pels_per_meter: self.x_pels_per_meter,
            y_pels_per_meter: self.y_pels_per_meter,
            color_table,
        })
    }

    fn pixel_end(&self, stop: &dyn Stop) -> crate::Result<Option<usize>> {
        let len = match self.comp {
            BmpCompression::Rle4 | BmpCompression::Rle8 => {
                return self.rle_end_before_profile(stop);
            }
            BmpCompression::Rgb | BmpCompression::Bitfields => self
                .width
                .checked_mul(usize::from(self.depth))
                .and_then(|bits| bits.div_ceil(32).checked_mul(4))
                .and_then(|stride| stride.checked_mul(self.height)),
            _ => None,
        };
        Ok(len.and_then(|len| self.bytes.pos.checked_add(len)))
    }

    /// Walk RLE packet boundaries up to the proposed profile offset. SizeImage
    /// is advisory, and a `00 01` inside an absolute packet is pixel data.
    fn rle_end_before_profile(&self, stop: &dyn Stop) -> crate::Result<Option<usize>> {
        let Some(start) = super::color::profile_offset(self.bytes.data) else {
            return Ok(None);
        };
        let Some(mut remaining) = self.bytes.data.get(self.bytes.pos..start) else {
            return Ok(None);
        };
        let mut packets = 0usize;
        while let Some(([count, code], payload)) = remaining.split_first_chunk::<2>() {
            if packets.is_multiple_of(1024) {
                stop.check()
                    .map_err(|reason| at!(BitmapError::from(reason)))?;
            }
            packets += 1;
            let skip = match (*count, *code) {
                (0, 1) => return Ok(Some(start - payload.len())),
                (0, 2) => 2,
                (0, n @ 3..=255) => {
                    let bytes = if self.depth == 4 {
                        usize::from(n).div_ceil(2)
                    } else {
                        usize::from(n)
                    };
                    bytes.next_multiple_of(2)
                }
                _ => 0,
            };
            let Some(rest) = payload.get(skip..) else {
                return Ok(None);
            };
            remaining = rest;
        }
        Ok(None)
    }

    fn bound_rle_to_pixel_data(&mut self, header: &BmpHeader) {
        if matches!(self.comp, BmpCompression::Rle4 | BmpCompression::Rle8)
            && let super::color::BmpColor::Embedded { start, .. } = header.color
            && header
                .color
                .profile(self.bytes.data, header.layout)
                .is_some()
        {
            self.bytes.data = &self.bytes.data[..start];
        }
    }

    #[allow(unused_assignments)]
    fn decode_headers(&mut self) -> crate::Result<()> {
        let len = self.bytes.data.len() as u64;
        self.decode_headers_inner(true, Some(len))
    }

    #[allow(unused_assignments)]
    fn decode_headers_inner(
        &mut self,
        check_available_bytes: bool,
        known_total_len: Option<u64>,
    ) -> crate::Result<()> {
        if self.decoded_headers {
            return Ok(());
        }

        let is_strict = self.permissiveness == BmpPermissiveness::Strict;
        let is_permissive = self.permissiveness == BmpPermissiveness::Permissive;

        if self.bytes.read_u8_err()? != b'B' || self.bytes.read_u8_err()? != b'M' {
            return Err(at!(BitmapError::UnrecognizedFormat));
        }

        // File size field (offset 2)
        let file_size_field = self.bytes.get_u32_le_err()?;
        // Reserved (4 bytes)
        self.bytes.skip(4)?;

        let hsize = self.bytes.get_u32_le_err()?;
        let ihsize = self.bytes.get_u32_le_err()?;

        // OS/2 can record the combined size of the file and info headers.
        let os2_header_size = (ihsize == 12 || ihsize == 64 || is_short_os2_header(ihsize))
            && file_size_field == 14 + ihsize;
        if is_strict
            && file_size_field != 0
            && !os2_header_size
            && let Some(data_len) = known_total_len
            && u64::from(file_size_field) != data_len
        {
            return Err(at!(BitmapError::InvalidHeader(alloc::format!(
                "BMP file size field ({file_size_field}) doesn't match actual size ({data_len})"
            ))));
        }

        if ihsize.saturating_add(14) > hsize {
            return Err(at!(BitmapError::InvalidHeader(
                "invalid BMP header size".into()
            )));
        }

        let (width, height, planes, bpp, compression);
        let mut color_used: u32 = 0;
        let mut external_alpha = false;
        match ihsize {
            12 => {
                // OS/2 BMPv1
                width = self.bytes.get_u16_le_err()? as u32;
                height = self.bytes.get_u16_le_err()? as u32;
                planes = self.bytes.get_u16_le_err()?;
                bpp = self.bytes.get_u16_le_err()?;
                compression = BmpCompression::Rgb;
            }
            size if is_short_os2_header(size) || matches!(size, 40 | 52 | 56 | 64 | 108 | 124) => {
                width = self.bytes.get_u32_le_err()?;
                height = self.bytes.get_u32_le_err()?;
                planes = self.bytes.get_u16_le_err()?;
                bpp = self.bytes.get_u16_le_err()?;
                compression = if ihsize >= 20 {
                    let code = self.bytes.get_u32_le_err()?;
                    external_alpha = ihsize == 40 && code == 6;
                    if external_alpha && hsize < 70 {
                        return Err(at!(BitmapError::InvalidHeader(
                            "BMP pixel offset overlaps external alpha mask".into()
                        )));
                    }
                    // OS/2 uses 3 for Huffman and 4 for RLE24, not Windows bitfields.
                    let os2 = ihsize == 64 || is_short_os2_header(ihsize);
                    let compression = match (os2, code, bpp) {
                        (_, 3, 1) if os2 || ihsize == 40 => Some(BmpCompression::Huffman),
                        (_, 4, 24) if os2 || ihsize == 40 => Some(BmpCompression::Rle24),
                        (true, 3.., _) => None,
                        _ => BmpCompression::from_u32(code, is_permissive),
                    };
                    match compression {
                        Some(c) => c,
                        None => {
                            return Err(at!(BitmapError::UnsupportedVariant(
                                UnsupportedKind::Type,
                                "unsupported BMP compression scheme".into(),
                            )));
                        }
                    }
                } else {
                    BmpCompression::Rgb
                };

                if ihsize >= 20 {
                    let mut optional_u32 = |end| {
                        if ihsize >= end {
                            self.bytes.get_u32_le_err()
                        } else {
                            Ok(0)
                        }
                    };
                    let image_size_field = optional_u32(24)?;
                    let x_pixels = optional_u32(28)?;
                    let y_pixels = optional_u32(32)?;
                    self.x_pels_per_meter = x_pixels;
                    self.y_pels_per_meter = y_pixels;
                    color_used = optional_u32(36)?;
                    let _important_colors = optional_u32(40)?;

                    // Strict: validate DPI and image data size fields
                    if is_strict {
                        // Resolution: must be non-negative and reasonable.
                        // Max ~1M pixels/meter ≈ 25,400 DPI, more than any real device.
                        const MAX_RESOLUTION: u32 = 1_000_000;
                        let x_signed = x_pixels as i32;
                        let y_signed = y_pixels as i32;
                        if x_signed < 0 || x_pixels > MAX_RESOLUTION {
                            return Err(at!(BitmapError::InvalidHeader(alloc::format!(
                                "BMP horizontal resolution out of range ({x_signed})"
                            ))));
                        }
                        if y_signed < 0 || y_pixels > MAX_RESOLUTION {
                            return Err(at!(BitmapError::InvalidHeader(alloc::format!(
                                "BMP vertical resolution out of range ({y_signed})"
                            ))));
                        }
                        // Image data size should be 0 or match expected (for uncompressed)
                        if image_size_field != 0 && compression == BmpCompression::Rgb && width > 0
                        {
                            let abs_height = u64::from((height as i32).unsigned_abs());
                            let expected_size = u64::from(width)
                                .checked_mul(u64::from(bpp))
                                .and_then(|bits| bits.checked_add(31))
                                .map(|bits| bits / 32)
                                .and_then(|dwords| dwords.checked_mul(4))
                                .and_then(|row_bytes| row_bytes.checked_mul(abs_height))
                                .ok_or_else(|| {
                                    at!(BitmapError::InvalidHeader(alloc::format!(
                                        "BMP image data size overflows for {width}x{abs_height} @ {bpp}bpp"
                                    )))
                                })?;
                            if u64::from(image_size_field) != expected_size {
                                return Err(at!(BitmapError::InvalidHeader(alloc::format!(
                                    "BMP image data size field ({image_size_field}) doesn't match expected ({expected_size})"
                                ))));
                            }
                        }
                    }

                    // Bitfield masks: embedded in header for ihsize >= 52
                    // (BITMAPV2INFOHEADER+), or external (after 40-byte header)
                    // when compression is BI_BITFIELDS.
                    if matches!(ihsize, 52 | 56 | 108 | 124)
                        || (ihsize == 40 && compression == BmpCompression::Bitfields)
                    {
                        self.rgb_bitfields[0] = self.bytes.get_u32_le_err()?;
                        self.rgb_bitfields[1] = self.bytes.get_u32_le_err()?;
                        self.rgb_bitfields[2] = self.bytes.get_u32_le_err()?;
                    }

                    if external_alpha || matches!(ihsize, 56 | 108 | 124) {
                        self.rgb_bitfields[3] = self.bytes.get_u32_le_err()?;
                    }

                    match ihsize {
                        42 | 44 | 46 | 48 | 60 | 64 => self.bytes.skip(ihsize as usize - 40)?,
                        108 => self.bytes.skip(52)?, // V4 color space, endpoints and gamma
                        124 => self.bytes.skip(68)?, // V4 fields plus V5 profile and intent
                        _ => {}
                    }
                }
            }
            _ => {
                return Err(at!(BitmapError::InvalidHeader(alloc::format!(
                    "unknown BMP info header size: {ihsize}"
                ))));
            }
        }

        // Planes validation (Standard and Strict reject planes != 1)
        if !is_permissive && planes != 1 {
            return Err(at!(BitmapError::InvalidHeader(alloc::format!(
                "BMP planes field is {planes}, expected 1"
            ))));
        }

        self.flip_vertically = (height as i32) > 0;
        self.height = (height as i32).unsigned_abs() as usize;
        self.width = width as usize;

        if self.width == 0 {
            return Err(at!(BitmapError::InvalidHeader("BMP width is zero".into())));
        }
        if self.height == 0 {
            return Err(at!(BitmapError::InvalidHeader("BMP height is zero".into())));
        }

        // Enforce the effective pixel-count ceiling on the *declared*
        // dimensions before the byte-availability heuristic below. A header
        // over the cap (e.g. 225 MP under the 120 MP default) must report the
        // resource limit as the reason it was rejected, not a downstream
        // "not enough pixel data" error. Mirrors `limits::check_dimensions`.
        let declared_pixels = (self.width as u64).saturating_mul(self.height as u64);
        if declared_pixels > self.max_pixels {
            return Err(at!(BitmapError::LimitExceeded(alloc::format!(
                "pixel count {declared_pixels} exceeds limit {}",
                self.max_pixels
            ))));
        }

        // RLE + top-down is forbidden by spec (Standard and Strict reject)
        if !is_permissive
            && !self.flip_vertically
            && matches!(
                compression,
                BmpCompression::Rle4
                    | BmpCompression::Rle8
                    | BmpCompression::Rle24
                    | BmpCompression::Huffman
            )
        {
            return Err(at!(BitmapError::InvalidData(
                "RLE compression with top-down row order is forbidden by BMP spec".into(),
            )));
        }

        if bpp == 0 {
            return Err(at!(BitmapError::InvalidHeader(
                "BMP bit depth is zero".into()
            )));
        }

        if matches!(compression, BmpCompression::Rle4 | BmpCompression::Rle8)
            && !matches!(
                (compression, bpp),
                (BmpCompression::Rle4, 4) | (BmpCompression::Rle8, 8)
            )
        {
            return Err(at!(BitmapError::UnsupportedVariant(
                UnsupportedKind::Feature,
                alloc::format!("unsupported BMP {compression:?} depth {bpp}")
            )));
        }

        match bpp {
            32 => self.pix_fmt = BmpPixelFormat::Rgba,
            24 => self.pix_fmt = BmpPixelFormat::Rgb,
            16 => {
                if compression == BmpCompression::Rgb {
                    self.pix_fmt = BmpPixelFormat::Rgb;
                } else if compression == BmpCompression::Bitfields {
                    // Only RGBA if the alpha mask is non-zero
                    if self.rgb_bitfields[3] != 0 {
                        self.pix_fmt = BmpPixelFormat::Rgba;
                    } else {
                        self.pix_fmt = BmpPixelFormat::Rgb;
                    }
                } else if matches!(compression, BmpCompression::Unknown(_)) {
                    self.pix_fmt = BmpPixelFormat::Rgb;
                }
            }
            8 => {
                if hsize.wrapping_sub(ihsize).wrapping_sub(14) > 0 || color_used > 0 {
                    self.pix_fmt = BmpPixelFormat::Pal8;
                } else {
                    self.pix_fmt = BmpPixelFormat::Gray8;
                }
            }
            1 | 2 | 4 => {
                if hsize.wrapping_sub(ihsize).wrapping_sub(14) > 0 || color_used > 0 {
                    self.pix_fmt = BmpPixelFormat::Pal8;
                } else {
                    return Err(at!(BitmapError::UnsupportedVariant(
                        UnsupportedKind::Feature,
                        alloc::format!("unknown palette for {}-color BMP", 1u32 << bpp)
                    )));
                }
            }
            _ => {
                return Err(at!(BitmapError::UnsupportedVariant(
                    UnsupportedKind::Type,
                    alloc::format!("BMP bit depth {bpp} unsupported")
                )));
            }
        }

        // Masks wider than 8 bits (10:10:10:2, 11:11:10) decode to Rgba16 so
        // no code bits are dropped. Wider than 16 cannot be held without loss.
        if compression == BmpCompression::Bitfields && matches!(bpp, 16 | 32) {
            let widest = self
                .rgb_bitfields
                .iter()
                .map(|m| m.count_ones())
                .max()
                .unwrap_or(0);
            if widest > 16 {
                return Err(at!(BitmapError::UnsupportedVariant(
                    UnsupportedKind::Feature,
                    alloc::format!("BMP bitfield mask of {widest} bits exceeds 16"),
                )));
            }
            if widest > 8 {
                self.pix_fmt = BmpPixelFormat::Rgba16;
            }
        }

        if self.pix_fmt == BmpPixelFormat::None {
            return Err(at!(BitmapError::UnsupportedVariant(
                UnsupportedKind::Feature,
                "unsupported BMP pixel format".into(),
            )));
        }

        self.comp = compression;
        self.depth = bpp;
        self.ihsize = ihsize;
        self.hsize = hsize;

        let p = self.hsize.saturating_sub(self.ihsize).saturating_sub(14);

        if self.pix_fmt == BmpPixelFormat::Pal8 {
            let max_colors = 1u32 << bpp;
            let mut colors = max_colors;

            if ihsize >= 36 {
                self.bytes.set_position(46)?;
                let t = self.bytes.get_u32_le_err()? as i32;
                if t < 0 || t > (1 << bpp) {
                    if !is_permissive {
                        return Err(at!(BitmapError::InvalidHeader(alloc::format!(
                            "BMP palette count ({t}) exceeds max for {bpp}-bit depth ({})",
                            1u32 << bpp
                        ))));
                    }
                    // Permissive: clamp to max
                } else if t != 0 {
                    colors = t as u32;
                }
            } else {
                let entry_size = if ihsize == 12 { 3 } else { 4 };
                colors = max_colors.min(p / entry_size);
            }

            // Palette location
            self.bytes.set_position((14 + ihsize) as usize)?;

            // OS/2: 3 bytes per entry
            if ihsize == 12 {
                if p < colors * 3 {
                    return Err(at!(BitmapError::InvalidData(
                        "invalid BMP palette entries".into(),
                    )));
                }
                for i in 0..colors.min(256) as usize {
                    let [b, g, r] = self.bytes.read_fixed_bytes_or_zero::<3>();
                    self.palette[i] = PaletteEntry {
                        red: r,
                        green: g,
                        blue: b,
                        alpha: 255,
                    };
                }
            } else {
                for i in 0..colors.min(256) as usize {
                    let [b, g, r, _] = self.bytes.read_fixed_bytes_or_zero::<4>();
                    self.palette[i] = PaletteEntry {
                        red: r,
                        green: g,
                        blue: b,
                        alpha: 255,
                    };
                }
            }
            self.palette_numbers = colors as usize;
        }

        // Pixel data starts at the data offset (hsize), or after the palette
        // if the data offset is too small (malformed BMP with wrong bfOffBits).
        let pixel_data_start = (hsize as usize).max(self.bytes.pos);
        self.bytes.set_position(pixel_data_start)?;
        if check_available_bytes && compression == BmpCompression::Rle24 {
            let compressed = super::rle24::payload(self.bytes.data, pixel_data_start, ihsize)?;
            check_rle_amplification(self.output_buf_size()?, compressed.len())?;
        }

        if check_available_bytes && compression == BmpCompression::Huffman {
            let available = self.bytes.data.len().saturating_sub(self.bytes.pos);
            if self.output_buf_size()? > available.saturating_mul(8192).max(64 * 1024) {
                return Err(at!(BitmapError::DecompressionBomb(
                    "Huffman output far exceeds the compressed size".into(),
                )));
            }
        }

        // For non-RLE (uncompressed) formats, validate that the available
        // pixel data is sufficient for the claimed dimensions. Without this,
        // a tiny file claiming millions of pixels causes a huge allocation
        // and an extremely slow iteration over zero-padded rows.
        if check_available_bytes
            && !matches!(
                compression,
                BmpCompression::Rle4
                    | BmpCompression::Rle8
                    | BmpCompression::Rle24
                    | BmpCompression::Huffman
            )
        {
            let available_bytes = self.bytes.data.len().saturating_sub(self.bytes.pos);
            // Width is read as u32 from the header; on 32-bit usize platforms
            // `width * bpp` can overflow even though `width * height * channels`
            // is later capped via `output_buf_size`. Use checked_mul to
            // restore the panic-free contract on 32-bit.
            let bytes_per_row = self
                .width
                .checked_mul(usize::from(bpp))
                .map(|v| v.div_ceil(8))
                .ok_or_else(|| {
                    at!(BitmapError::DimensionsTooLarge {
                        width: self.width as u32,
                        height: self.height as u32,
                    })
                })?;

            if bytes_per_row > 0 && available_bytes < bytes_per_row {
                // Not enough data for even a single scanline
                if !is_permissive {
                    return Err(at!(BitmapError::InvalidData(alloc::format!(
                        "BMP pixel data too short: {available_bytes} bytes available, \
                         need at least {bytes_per_row} for one row of {}×{} @ {bpp}bpp",
                        self.width,
                        self.height
                    ))));
                }
            }

            // Cap: output size must not exceed 1024× the available input data.
            // Uncompressed BMP expands at most ~4× (1bpp → 3 bytes RGB) per
            // input byte; 1024× is extremely generous and only catches
            // pathological headers on tiny inputs.
            let output_size = self
                .width
                .saturating_mul(self.height)
                .saturating_mul(self.pix_fmt.bytes_per_pixel());
            let max_reasonable = available_bytes.saturating_mul(1024);
            if output_size > max_reasonable && available_bytes < 1024 * 1024 {
                return Err(at!(BitmapError::DecompressionBomb(alloc::format!(
                    "BMP claims {}×{} @ {bpp}bpp ({output_size} output bytes) \
                     but only {available_bytes} bytes of pixel data available",
                    self.width,
                    self.height
                ))));
            }
        }

        self.decoded_headers = true;

        Ok(())
    }

    fn output_buf_size(&self) -> crate::Result<usize> {
        self.width
            .checked_mul(self.height)
            .and_then(|wh| wh.checked_mul(self.pix_fmt.bytes_per_pixel()))
            .filter(|&size| size <= Self::MAX_OUTPUT_BYTES)
            .ok_or_else(|| {
                at!(BitmapError::DimensionsTooLarge {
                    width: self.width as u32,
                    height: self.height as u32,
                })
            })
    }

    /// `self.width * factor`, returning `DimensionsTooLarge` on usize overflow.
    /// Header-parsed width is u32; on 32-bit usize platforms even modest
    /// per-row factors (e.g. `bpp=32`) can overflow without this check.
    fn width_times(&self, factor: usize) -> crate::Result<usize> {
        self.width.checked_mul(factor).ok_or_else(|| {
            at!(BitmapError::DimensionsTooLarge {
                width: self.width as u32,
                height: self.height as u32,
            })
        })
    }

    fn decode_into<const PRESERVE_BGRA: bool>(
        &mut self,
        buf: &mut [u8],
        stop: &dyn Stop,
    ) -> crate::Result<()> {
        let output_size = self.output_buf_size()?;
        let buf = &mut buf[0..output_size];

        // Unknown compression (Permissive only): zero-fill output
        if let BmpCompression::Unknown(_) = self.comp {
            buf.fill(0);
            return Ok(());
        }

        if self.comp == BmpCompression::Huffman {
            let mut packed =
                alloc_util::alloc_zeroed(self.alloc_pref, true, self.width.div_ceil(8))?;
            let data = &self.bytes.data[self.bytes.pos..];
            let stride = self.width * 3;
            super::huffman::walk(
                data,
                self.width as u32,
                self.height as u32,
                || {
                    stop.check()
                        .map_err(|reason| at!(BitmapError::from(reason)))
                },
                |row| {
                    let y = self.height - 1 - row.index() as usize;
                    row.paint(&mut packed)
                        .expect("row buffer matches declared width");
                    let out = &mut buf[y * stride..(y + 1) * stride];
                    for (x, pixel) in out.as_chunks_mut::<3>().0.iter_mut().enumerate() {
                        let index = usize::from((packed[x / 8] >> (7 - x % 8)) & 1);
                        if index >= self.palette_numbers {
                            return Err(at!(BitmapError::InvalidData(
                                "OS/2 Huffman palette index is out of range".into(),
                            )));
                        }
                        let entry = self.palette[index];
                        *pixel = if PRESERVE_BGRA {
                            [entry.blue, entry.green, entry.red]
                        } else {
                            [entry.red, entry.green, entry.blue]
                        };
                    }
                    Ok(())
                },
            )?;
            return Ok(());
        }

        if self.comp == BmpCompression::Rle24 {
            let data = super::rle24::payload(self.bytes.data, self.bytes.pos, self.ihsize)?;
            buf.fill(0);
            super::rle24::decode(data, self.width, self.height, buf, || {
                stop.check()
                    .map_err(|reason| at!(BitmapError::from(reason)))
            })?;
            if PRESERVE_BGRA {
                crate::swizzle::swap_rb_3(buf);
            }
            return Ok(());
        }

        if self.comp == BmpCompression::Rle4 || self.comp == BmpCompression::Rle8 {
            let scanline_data = self.decode_rle(stop)?;
            if self.pix_fmt == BmpPixelFormat::Pal8 {
                self.expand_palette(&scanline_data, buf, false)?;
                self.flip_vertically = true;
            } else {
                // RLE8 without a color table is grayscale. The RLE walker
                // already placed the rows in display order.
                buf.copy_from_slice(&scanline_data);
                self.flip_vertically = false;
            }
        } else {
            match self.depth {
                8 | 16 | 24 | 32 => {
                    if self.pix_fmt == BmpPixelFormat::Pal8 {
                        self.expand_palette_from_remaining_bytes(buf, true)?;
                        self.flip_vertically ^= true;
                    } else if self.depth == 32 || self.depth == 16 {
                        let pad_size = self.width_times(self.pix_fmt.bytes_per_pixel())?;

                        if (self.rgb_bitfields == [0; 4] || self.comp != BmpCompression::Bitfields)
                            && self.depth == 16
                        {
                            self.rgb_bitfields = [31 << 10, 31 << 5, 31, 31];
                        }

                        if (self.rgb_bitfields == [0; 4] || self.comp != BmpCompression::Bitfields)
                            && self.depth == 32
                        {
                            let opaque = self.comp == BmpCompression::Bitfields;
                            for row_idx in 0..self.height {
                                if row_idx % 16 == 0 {
                                    stop.check().map_err(|r| at!(BitmapError::from(r)))?;
                                }
                                let y = if self.flip_vertically {
                                    self.height - 1 - row_idx
                                } else {
                                    row_idx
                                };
                                let out = &mut buf[y * pad_size..(y + 1) * pad_size];
                                let end = self.bytes.pos.saturating_add(pad_size);
                                if let Some(src) = self.bytes.data.get(self.bytes.pos..end) {
                                    self.bytes.pos = end;
                                    if PRESERVE_BGRA {
                                        out.copy_from_slice(src);
                                    } else {
                                        crate::swizzle::swap_rb_4_into(src, out);
                                    }
                                    if opaque {
                                        for pixel in out.as_chunks_mut::<4>().0 {
                                            pixel[3] = 255;
                                        }
                                    }
                                    continue;
                                }
                                // Retain per-pixel padding and cursor semantics for truncated rows.
                                for a in out.as_chunks_mut::<4>().0.iter_mut() {
                                    let mut pixels = self.bytes.read_fixed_bytes_or_zero::<4>();
                                    if !PRESERVE_BGRA {
                                        pixels.swap(0, 2);
                                    }
                                    if opaque {
                                        pixels[3] = 255;
                                    }
                                    a.copy_from_slice(&pixels);
                                }
                            }
                            return Ok(());
                        } else if self.pix_fmt == BmpPixelFormat::Rgba16 {
                            let masks = self.rgb_bitfields;
                            let in_px = usize::from(self.depth / 8);
                            let in_row_bytes = self
                                .width_times(in_px)?
                                .checked_add(3)
                                .map(|v| v & !3usize)
                                .ok_or_else(|| {
                                    at!(BitmapError::DimensionsTooLarge {
                                        width: self.width as u32,
                                        height: self.height as u32,
                                    })
                                })?;
                            for (row_idx, out) in buf.rchunks_exact_mut(pad_size).enumerate() {
                                if row_idx % 16 == 0 {
                                    stop.check().map_err(|r| at!(BitmapError::from(r)))?;
                                }
                                let mut bytes_read = 0usize;
                                for px in out.as_chunks_mut::<8>().0.iter_mut() {
                                    let v = if in_px == 4 {
                                        self.bytes.get_u32_le()
                                    } else {
                                        u32::from(u16::from_le_bytes(
                                            self.bytes.read_fixed_bytes_or_zero::<2>(),
                                        ))
                                    };
                                    bytes_read += in_px;
                                    for (c, &m) in masks.iter().enumerate() {
                                        let w = if c == 3 && m == 0 {
                                            u16::MAX
                                        } else {
                                            bitfield_to_u16(v, m)
                                        };
                                        px[2 * c..2 * c + 2].copy_from_slice(&w.to_ne_bytes());
                                    }
                                }
                                let _ = self.bytes.skip(in_row_bytes.saturating_sub(bytes_read));
                            }
                            // Already in RGBA order; there is no BGRA16 layout to swap into.
                            self.image_in_bgra = true;
                        } else {
                            let [mr, mg, mb, ma] = self.rgb_bitfields;
                            let rshift =
                                (32u32.wrapping_sub(mr.leading_zeros())).wrapping_sub(8) as i32;
                            let gshift =
                                (32u32.wrapping_sub(mg.leading_zeros())).wrapping_sub(8) as i32;
                            let bshift =
                                (32u32.wrapping_sub(mb.leading_zeros())).wrapping_sub(8) as i32;
                            let ashift =
                                (32u32.wrapping_sub(ma.leading_zeros())).wrapping_sub(8) as i32;

                            let rcount = mr.count_ones();
                            let gcount = mg.count_ones();
                            let bcount = mb.count_ones();
                            let acount = ma.count_ones();

                            let conv_function = |v: u32, a: &mut [u8]| {
                                if PRESERVE_BGRA {
                                    a[0] = shift_signed(v & mb, bshift, bcount) as u8;
                                    a[1] = shift_signed(v & mg, gshift, gcount) as u8;
                                    a[2] = shift_signed(v & mr, rshift, rcount) as u8;
                                } else {
                                    a[0] = shift_signed(v & mr, rshift, rcount) as u8;
                                    a[1] = shift_signed(v & mg, gshift, gcount) as u8;
                                    a[2] = shift_signed(v & mb, bshift, bcount) as u8;
                                }
                                if a.len() > 3 {
                                    if ma == 0 {
                                        a[3] = 255;
                                    } else {
                                        a[3] = shift_signed(v & ma, ashift, acount) as u8;
                                    }
                                }
                            };

                            if self.depth == 32 {
                                for (row_idx, out) in buf.rchunks_exact_mut(pad_size).enumerate() {
                                    if row_idx % 16 == 0 {
                                        stop.check().map_err(|r| at!(BitmapError::from(r)))?;
                                    }
                                    for raw_pix in out.as_chunks_mut::<4>().0.iter_mut() {
                                        let v = self.bytes.get_u32_le();
                                        conv_function(v, raw_pix);
                                    }
                                }
                                self.image_in_bgra = true;
                            } else if self.depth == 16 {
                                let num_components = self.pix_fmt.bytes_per_pixel();
                                let in_row_bytes = self
                                    .width_times(2)?
                                    .checked_add(3)
                                    .map(|v| v & !3usize)
                                    .ok_or_else(|| {
                                        at!(BitmapError::DimensionsTooLarge {
                                            width: self.width as u32,
                                            height: self.height as u32,
                                        })
                                    })?;

                                for (row_idx, out) in buf.rchunks_exact_mut(pad_size).enumerate() {
                                    if row_idx % 16 == 0 {
                                        stop.check().map_err(|r| at!(BitmapError::from(r)))?;
                                    }
                                    let mut bytes_read = 0usize;
                                    for raw_pix in out.chunks_exact_mut(num_components) {
                                        let v = u32::from(u16::from_le_bytes(
                                            self.bytes.read_fixed_bytes_or_zero::<2>(),
                                        ));
                                        bytes_read += 2;
                                        conv_function(v, raw_pix);
                                    }
                                    let padding = in_row_bytes.saturating_sub(bytes_read);
                                    let _ = self.bytes.skip(padding);
                                }
                                self.image_in_bgra = true;
                            }
                        }
                        self.flip_vertically ^= true;
                    } else {
                        // 8-bit grayscale (num_components == 1) and 24-bit RGB
                        // (num_components == 3) share this scanline reader. The
                        // BGR->RGB channel swap below applies only to 24-bit RGB:
                        // Gray8 is a single channel and must not be swizzled, or
                        // its scanlines get scrambled in 3-byte groups.
                        let num_components = self.pix_fmt.bytes_per_pixel();
                        let out_width = self.width_times(num_components)?;
                        let in_width = self
                            .width_times(usize::from(self.depth))?
                            .checked_add(31)
                            .map(|v| (v / 8) & !3usize)
                            .ok_or_else(|| {
                                at!(BitmapError::DimensionsTooLarge {
                                    width: self.width as u32,
                                    height: self.height as u32,
                                })
                            })?;

                        let swap_channels = !PRESERVE_BGRA && num_components == 3;
                        for (row_idx, out) in buf.rchunks_exact_mut(out_width).enumerate() {
                            if row_idx % 16 == 0 {
                                stop.check().map_err(|r| at!(BitmapError::from(r)))?;
                            }
                            self.bytes.read_exact_bytes(out)?;
                            let _ = self.bytes.skip(in_width.saturating_sub(out_width));
                            if swap_channels {
                                crate::swizzle::swap_rb_3(out);
                            }
                        }
                        // Only RGB data is now in BGR order awaiting the final
                        // swizzle; Gray8 has no channel order to track.
                        if num_components == 3 {
                            self.image_in_bgra = true;
                        }
                        self.flip_vertically ^= true;
                    }
                }
                1 | 2 | 4 => {
                    if self.pix_fmt != BmpPixelFormat::Pal8 {
                        return Err(at!(BitmapError::UnsupportedVariant(
                            UnsupportedKind::Feature,
                            "bit depths < 8 must have a palette".into(),
                        )));
                    }
                    let width_bytes = self
                        .width
                        .checked_add(7)
                        .map(|v| (v >> 3) << 3)
                        .ok_or_else(|| {
                            at!(BitmapError::DimensionsTooLarge {
                                width: self.width as u32,
                                height: self.height as u32,
                            })
                        })?;
                    let in_width_bytes = self.width_times(usize::from(self.depth))?.div_ceil(8);
                    // BMP rows are padded to 4-byte boundaries. Reading only
                    // ceil(w*depth/8) bytes per row (as this branch used to)
                    // left the padding in the stream, shifting every following
                    // scanline — silently scrambled output for any width whose
                    // packed row isn't a multiple of 4 (sweep issue #20). The
                    // 8/16/24-bit branches already skip the aligned stride.
                    let in_stride = self
                        .width_times(usize::from(self.depth))?
                        .checked_add(31)
                        .map(|v| (v / 8) & !3usize)
                        .ok_or_else(|| {
                            at!(BitmapError::DimensionsTooLarge {
                                width: self.width as u32,
                                height: self.height as u32,
                            })
                        })?;
                    let mut in_width_buf = vec![0u8; in_width_bytes];
                    let scanline_size = width_bytes * 3;
                    let mut scanline_bytes = vec![0u8; scanline_size];

                    let row_out_size = (3 + usize::from(self.is_alpha)) * self.width;
                    for (row_idx, out_bytes) in buf.rchunks_exact_mut(row_out_size).enumerate() {
                        if row_idx % 16 == 0 {
                            stop.check().map_err(|r| at!(BitmapError::from(r)))?;
                        }
                        self.bytes.read_exact_bytes(&mut in_width_buf)?;
                        let _ = self.bytes.skip(in_stride.saturating_sub(in_width_bytes));
                        expand_bits_to_byte(
                            self.depth as usize,
                            true,
                            &in_width_buf,
                            &mut scanline_bytes,
                        );
                        self.expand_palette(&scanline_bytes, out_bytes, true)?;
                    }
                    self.flip_vertically ^= true;
                }
                d => {
                    return Err(at!(BitmapError::UnsupportedVariant(
                        UnsupportedKind::Type,
                        alloc::format!("unhandled BMP bit depth: {d}")
                    )));
                }
            }
        }

        // Flip if needed
        if self.flip_vertically {
            let length = self.width_times(self.pix_fmt.bytes_per_pixel())?;
            let mut scanline = vec![0u8; length];
            let mid = buf.len() / 2;
            let (in_img_top, in_img_bottom) = buf.split_at_mut(mid);

            for (in_dim, out_dim) in in_img_top
                .chunks_exact_mut(length)
                .zip(in_img_bottom.rchunks_exact_mut(length))
            {
                scanline.copy_from_slice(in_dim);
                in_dim.copy_from_slice(out_dim);
                out_dim.copy_from_slice(&scanline);
            }
        }

        // Convert to BGR(A) if requested and not already done
        if PRESERVE_BGRA && !self.image_in_bgra {
            match self.pix_fmt.bytes_per_pixel() {
                3 => crate::swizzle::swap_rb_3(buf),
                4 => crate::swizzle::swap_rb_4(buf),
                _ => {}
            }
        }

        Ok(())
    }

    fn expand_palette(&self, in_bytes: &[u8], buf: &mut [u8], unpad: bool) -> crate::Result<()> {
        let palette = &self.palette;
        let pad = usize::from(unpad) * (((-(self.width as i32)) as u32) & 3) as usize;
        let validate = self.permissiveness != BmpPermissiveness::Permissive;

        if self.is_alpha {
            for (out_stride, in_stride) in buf
                .rchunks_exact_mut(self.width * 4)
                .take(self.height)
                .zip(in_bytes.chunks_exact(self.width + pad))
            {
                for (pal_byte, chunks) in in_stride
                    .iter()
                    .zip(out_stride.as_chunks_mut::<4>().0.iter_mut())
                {
                    let idx = usize::from(*pal_byte);
                    if validate && idx >= self.palette_numbers {
                        return Err(at!(BitmapError::InvalidData(alloc::format!(
                            "palette index {idx} out of range (palette has {} entries)",
                            self.palette_numbers
                        ))));
                    }
                    let entry = palette[idx];
                    chunks[0] = entry.red;
                    chunks[1] = entry.green;
                    chunks[2] = entry.blue;
                    chunks[3] = entry.alpha;
                }
            }
        } else {
            for (out_stride, in_stride) in buf
                .rchunks_exact_mut(self.width * 3)
                .take(self.height)
                .zip(in_bytes.chunks_exact(self.width + pad))
            {
                for (pal_byte, chunks) in in_stride
                    .iter()
                    .zip(out_stride.as_chunks_mut::<3>().0.iter_mut())
                {
                    let idx = usize::from(*pal_byte);
                    if validate && idx >= self.palette_numbers {
                        return Err(at!(BitmapError::InvalidData(alloc::format!(
                            "palette index {idx} out of range (palette has {} entries)",
                            self.palette_numbers
                        ))));
                    }
                    let entry = palette[idx];
                    chunks[0] = entry.red;
                    chunks[1] = entry.green;
                    chunks[2] = entry.blue;
                }
            }
        }
        Ok(())
    }

    fn expand_palette_from_remaining_bytes(
        &mut self,
        buf: &mut [u8],
        unpad: bool,
    ) -> crate::Result<()> {
        let pad = usize::from(unpad) * (((-(self.width as i32)) as u32) & 3) as usize;
        let validate = self.permissiveness != BmpPermissiveness::Permissive;

        if self.is_alpha {
            for out_stride in buf.rchunks_exact_mut(self.width * 4).take(self.height) {
                for chunks in out_stride.as_chunks_mut::<4>().0.iter_mut() {
                    let byte = self.bytes.read_u8();
                    let idx = usize::from(byte);
                    if validate && idx >= self.palette_numbers {
                        return Err(at!(BitmapError::InvalidData(alloc::format!(
                            "palette index {idx} out of range (palette has {} entries)",
                            self.palette_numbers
                        ))));
                    }
                    let entry = self.palette[idx];
                    chunks[0] = entry.red;
                    chunks[1] = entry.green;
                    chunks[2] = entry.blue;
                    chunks[3] = entry.alpha;
                }
                self.bytes.skip(pad)?;
            }
        } else {
            for out_stride in buf.rchunks_exact_mut(self.width * 3).take(self.height) {
                for chunks in out_stride.as_chunks_mut::<3>().0.iter_mut() {
                    let byte = self.bytes.read_u8();
                    let idx = usize::from(byte);
                    if validate && idx >= self.palette_numbers {
                        return Err(at!(BitmapError::InvalidData(alloc::format!(
                            "palette index {idx} out of range (palette has {} entries)",
                            self.palette_numbers
                        ))));
                    }
                    let entry = self.palette[idx];
                    chunks[0] = entry.red;
                    chunks[1] = entry.green;
                    chunks[2] = entry.blue;
                }
                self.bytes.skip(pad)?;
            }
        }
        Ok(())
    }

    fn decode_rle(&mut self, stop: &dyn Stop) -> crate::Result<Vec<u8>> {
        let depth = if self.depth < 8 { 8 } else { self.depth };

        let pixel_bits = self
            .width
            .checked_mul(self.height)
            .and_then(|v| v.checked_mul(usize::from(depth)))
            .ok_or_else(|| {
                at!(BitmapError::DimensionsTooLarge {
                    width: self.width as u32,
                    height: self.height as u32,
                })
            })?;

        let alloc_size = pixel_bits.checked_add(7).ok_or_else(|| {
            at!(BitmapError::DimensionsTooLarge {
                width: self.width as u32,
                height: self.height as u32,
            })
        })? >> 3;

        if alloc_size > Self::MAX_OUTPUT_BYTES {
            return Err(at!(BitmapError::DimensionsTooLarge {
                width: self.width as u32,
                height: self.height as u32,
            }));
        }

        // Decompression-bomb guard. RLE4/RLE8 expand by at most ~127 output
        // bytes per input byte (a 2-byte encoded run yields ≤255 indices). A
        // declared output far larger than the whole file could possibly encode
        // is a bomb or a truncated header — reject it instead of allocating and
        // post-processing a near-output-cap buffer (palette expansion, flip,
        // format conversion all run per output pixel) for a tiny input. A
        // 158-byte file declaring ~2.7e8 pixels otherwise cost ~18 s of work
        // (fuzz DoS). The 256× factor leaves ~2× headroom over the worst legit
        // ratio; the 64 KiB floor keeps small images decodable from tiny input.
        check_rle_amplification(alloc_size, self.bytes.data.len())?;

        // RLE-decompressed output sized from the header-declared `alloc_size`
        // (already bomb-ratio-guarded above) → default fallible.
        let mut pixels = alloc_util::alloc_zeroed(self.alloc_pref, true, alloc_size)?;
        let mut line = (self.height - 1) as i32;
        let mut pos = 0usize;

        if !(self.depth == 4 || self.depth == 8 || self.depth == 16 || self.depth == 32) {
            return Err(at!(BitmapError::UnsupportedVariant(
                UnsupportedKind::Feature,
                alloc::format!("unknown depth + RLE combination: depth {}", self.depth)
            )));
        }

        stop.check().map_err(|r| at!(BitmapError::from(r)))?;

        if self.depth == 4 {
            self.decode_rle4(&mut pixels, &mut line, &mut pos)?;
        } else {
            self.decode_rle8plus(&mut pixels, &mut line, &mut pos, stop)?;
        }

        Ok(pixels)
    }

    fn decode_rle4(
        &mut self,
        pixels: &mut [u8],
        line: &mut i32,
        pos: &mut usize,
    ) -> crate::Result<()> {
        let mut rle_code: u16;
        let mut stream_byte: u8;

        // Stop when the RLE stream is exhausted, matching `decode_rle8plus`. A
        // well-formed RLE4 stream ends with the `00 01` end-of-bitmap escape
        // (returns Ok below) before EOF; without this guard a truncated stream
        // makes `read_u8()` return 0 forever (read as the `00 00` end-of-line
        // escape), spinning `*line` down from a huge declared height — a tiny
        // input with height ≈ 2.7e8 looped ~18 s (fuzz zenbitmaps DoS). The
        // bound is now O(input), not O(height).
        while *line >= 0 && *pos <= self.width && !self.bytes.eof() {
            rle_code = u16::from(self.bytes.read_u8());

            if rle_code == 0 {
                stream_byte = self.bytes.read_u8();

                if stream_byte == 0 {
                    *line -= 1;
                    if *line < 0 {
                        if self.bytes.get_u16_be() == 1
                            || self.permissiveness == BmpPermissiveness::Permissive
                        {
                            return Ok(());
                        }
                        return Err(at!(BitmapError::InvalidData("RLE4 line underflow".into())));
                    }
                    *pos = 0;
                    continue;
                } else if stream_byte == 1 {
                    return Ok(());
                } else if stream_byte == 2 {
                    stream_byte = self.bytes.read_u8();
                    *pos += usize::from(stream_byte);
                    stream_byte = self.bytes.read_u8();
                    *line -= i32::from(stream_byte);
                    if *line < 0 {
                        if self.permissiveness == BmpPermissiveness::Permissive {
                            return Ok(());
                        }
                        return Err(at!(BitmapError::InvalidData("RLE4 line underflow".into())));
                    }
                } else {
                    let odd_pixel = usize::from(stream_byte & 1);
                    rle_code = u16::from(stream_byte).div_ceil(2);
                    let extra_byte = usize::from(rle_code & 0x01);

                    for i in 0..rle_code {
                        if *pos >= self.width {
                            break;
                        }
                        let row_start = *line as usize * self.width;
                        stream_byte = self.bytes.read_u8();
                        if row_start + *pos < pixels.len() {
                            pixels[row_start + *pos] = stream_byte >> 4;
                        }
                        *pos += 1;

                        if i + 1 == rle_code && odd_pixel > 0 {
                            break;
                        }
                        if *pos >= self.width {
                            break;
                        }
                        if row_start + *pos < pixels.len() {
                            pixels[row_start + *pos] = stream_byte & 0x0F;
                        }
                        *pos += 1;
                    }
                    let _ = self.bytes.skip(usize::from(extra_byte > 0));
                }
            } else {
                if *pos + usize::from(rle_code) > self.width + 1 {
                    if self.permissiveness == BmpPermissiveness::Permissive {
                        // Consume stream byte, skip this run
                        let _ = self.bytes.read_u8();
                        continue;
                    }
                    return Err(at!(BitmapError::InvalidData(
                        "RLE4 frame pointer out of bounds".into(),
                    )));
                }
                stream_byte = self.bytes.read_u8();
                let row_start = *line as usize * self.width;

                for i in 0..rle_code {
                    if *pos >= self.width {
                        break;
                    }
                    let idx = row_start + *pos;
                    if idx < pixels.len() {
                        if (i & 1) == 0 {
                            pixels[idx] = stream_byte >> 4;
                        } else {
                            pixels[idx] = stream_byte & 0x0F;
                        }
                    }
                    *pos += 1;
                }
            }
        }
        Ok(())
    }

    fn decode_rle8plus(
        &mut self,
        pixels: &mut [u8],
        line: &mut i32,
        pos: &mut usize,
        stop: &dyn Stop,
    ) -> crate::Result<()> {
        let mut check_counter = 0u32;

        while !self.bytes.eof() {
            check_counter += 1;
            if check_counter.is_multiple_of(1024) {
                stop.check().map_err(|r| at!(BitmapError::from(r)))?;
            }

            let p1 = self.bytes.read_u8();
            if p1 == 0 {
                let p2 = self.bytes.read_u8();
                if p2 == 0 {
                    // End of line
                    *line -= 1;
                    if *line < 0 {
                        if self.bytes.get_u16_be() == 1
                            || self.permissiveness == BmpPermissiveness::Permissive
                        {
                            return Ok(());
                        }
                        return Err(at!(BitmapError::InvalidData(
                            "RLE line beyond picture bounds".into(),
                        )));
                    }
                    *pos = 0;
                    continue;
                } else if p2 == 1 {
                    return Ok(());
                } else if p2 == 2 {
                    let dx = self.bytes.read_u8();
                    let dy = self.bytes.read_u8();
                    // Use checked_add to prevent usize wrap on 32-bit targets:
                    // a maliciously crafted RLE stream that issues many "delta"
                    // escapes can otherwise accumulate `*pos` past usize::MAX.
                    *pos = match pos.checked_add(usize::from(dx)) {
                        Some(v) => v,
                        None => {
                            if self.permissiveness == BmpPermissiveness::Permissive {
                                return Ok(());
                            }
                            return Err(at!(BitmapError::InvalidData(
                                "RLE delta column overflow".into(),
                            )));
                        }
                    };
                    *line -= i32::from(dy);
                    if *line < 0 {
                        if self.permissiveness == BmpPermissiveness::Permissive {
                            return Ok(());
                        }
                        return Err(at!(BitmapError::InvalidData(
                            "RLE delta line underflow".into()
                        )));
                    }
                    continue;
                }

                // Absolute mode
                let row_start = *line as usize * self.width;
                let output_slice_start = row_start + *pos;

                if output_slice_start + usize::from(p2) * usize::from(self.depth >> 3)
                    > pixels.len()
                {
                    // Skip invalid data
                    let _ = self.bytes.skip(2 * usize::from(self.depth >> 3));
                    continue;
                }

                match self.depth {
                    8 | 24 => {
                        let size = usize::from(p2) * usize::from(self.depth >> 3);
                        if output_slice_start + size <= pixels.len() {
                            self.bytes.read_exact_bytes(
                                &mut pixels[output_slice_start..output_slice_start + size],
                            )?;
                        }
                        *pos += size;
                        if self.depth == 8 && (p2 & 1) == 1 {
                            let _ = self.bytes.skip(1);
                        }
                    }
                    16 => {
                        for chunk in pixels[output_slice_start..]
                            .as_chunks_mut::<2>()
                            .0
                            .iter_mut()
                            .take(usize::from(p2))
                        {
                            chunk[0] = self.bytes.read_u8();
                            chunk[1] = self.bytes.read_u8();
                        }
                        *pos += 2 * usize::from(p2);
                    }
                    32 => {
                        for chunk in pixels[output_slice_start..]
                            .as_chunks_mut::<4>()
                            .0
                            .iter_mut()
                            .take(usize::from(p2))
                        {
                            chunk[0] = self.bytes.read_u8();
                            chunk[1] = self.bytes.read_u8();
                            chunk[2] = self.bytes.read_u8();
                            chunk[3] = self.bytes.read_u8();
                        }
                        *pos += 4 * usize::from(p2);
                    }
                    _ => {}
                }
            } else {
                // Run of pixels
                let row_start = *line as usize * self.width;
                let byte_depth = usize::from(self.depth >> 3);

                if *pos + (usize::from(p1) * byte_depth) > pixels.len().saturating_sub(row_start) {
                    if self.permissiveness == BmpPermissiveness::Permissive {
                        // Clamp: skip this run, consume the pixel data from stream
                        match self.depth {
                            8 => {
                                let _ = self.bytes.read_u8();
                            }
                            16 => {
                                let _ = self.bytes.read_u8();
                                let _ = self.bytes.read_u8();
                            }
                            24 => {
                                for _ in 0..3 {
                                    let _ = self.bytes.read_u8();
                                }
                            }
                            32 => {
                                for _ in 0..4 {
                                    let _ = self.bytes.read_u8();
                                }
                            }
                            _ => {}
                        }
                        continue;
                    }
                    return Err(at!(BitmapError::InvalidData("RLE position overrun".into())));
                }

                let output_start = row_start + *pos;
                let mut pix = [0u8; 4];

                match self.depth {
                    8 => {
                        pix[0] = self.bytes.read_u8();
                        let end = (output_start + usize::from(p1)).min(pixels.len());
                        pixels[output_start..end].fill(pix[0]);
                        *pos += usize::from(p1);
                    }
                    16 => {
                        pix[0] = self.bytes.read_u8();
                        pix[1] = self.bytes.read_u8();
                        for chunk in pixels[output_start..]
                            .as_chunks_mut::<2>()
                            .0
                            .iter_mut()
                            .take(usize::from(p1))
                        {
                            chunk[0..2].copy_from_slice(&pix[..2]);
                        }
                        *pos += 2 * usize::from(p1);
                    }
                    24 => {
                        pix[0] = self.bytes.read_u8();
                        pix[1] = self.bytes.read_u8();
                        pix[2] = self.bytes.read_u8();
                        for chunk in pixels[output_start..]
                            .as_chunks_mut::<3>()
                            .0
                            .iter_mut()
                            .take(usize::from(p1))
                        {
                            chunk[0..3].copy_from_slice(&pix[..3]);
                        }
                        *pos += 3 * usize::from(p1);
                    }
                    32 => {
                        pix[0] = self.bytes.read_u8();
                        pix[1] = self.bytes.read_u8();
                        pix[2] = self.bytes.read_u8();
                        pix[3] = self.bytes.read_u8();
                        for chunk in pixels[output_start..]
                            .as_chunks_mut::<4>()
                            .0
                            .iter_mut()
                            .take(usize::from(p1))
                        {
                            chunk[0..4].copy_from_slice(&pix[..4]);
                        }
                        *pos += 4 * usize::from(p1);
                    }
                    _ => {}
                }
            }
        }
        Ok(())
    }
}

fn check_rle_amplification(output: usize, input: usize) -> crate::Result<()> {
    let ratio_cap = input.saturating_mul(256).max(64 * 1024);
    if output > ratio_cap {
        return Err(at!(BitmapError::DecompressionBomb(
            "RLE output far exceeds the compressed size".into(),
        )));
    }
    Ok(())
}

/// Pre-validated state for zero-allocation strip decoding of uncompressed BMPs.
#[cfg(feature = "zencodec")]
pub(crate) struct BmpStripPlan {
    pub header: BmpHeader,
    pub data_offset: usize,
    pub in_stride: usize,
    pub bottom_up: bool,
    pub can_stream_rows: bool,
    width: usize,
    depth: u16,
    pix_fmt: BmpPixelFormat,
    comp: BmpCompression,
    rgb_bitfields: [u32; 4],
    palette: [PaletteEntry; 256],
    palette_numbers: usize,
    is_alpha: bool,
    validate_palette: bool,
    /// Pre-allocated scratch for 1/2/4-bit bit-expansion (empty for >= 8bpp).
    expand_buf: Vec<u8>,
}

#[cfg(feature = "zencodec")]
/// Parse a BMP header from `prefix` for incremental strip decoding.
///
/// Returns `Ok(None)` when `prefix` is too short to hold the header/palette/pixel
/// offset and `at_end` is false. Sets `can_stream_rows = true` for complete
/// uncompressed BMPs (both top-down and bottom-up) and `false` when the file
/// requires whole-file decoding (RLE4/RLE8, Permissive zero-padding, or
/// truncated input whose one-shot behavior may zero-pad).
pub(crate) fn parse_header_for_strips(
    prefix: &[u8],
    at_end: bool,
    total_len: Option<u64>,
    permissiveness: BmpPermissiveness,
    limits: Option<&crate::limits::Limits>,
    alloc_pref: AllocPref,
    stop: &dyn Stop,
) -> crate::Result<Option<BmpStripPlan>> {
    if prefix.len() < 2 {
        return if at_end {
            Err(at!(BitmapError::UnexpectedEof))
        } else {
            Ok(None)
        };
    }
    if prefix[0] != b'B' || prefix[1] != b'M' {
        return Err(at!(BitmapError::UnrecognizedFormat));
    }
    if prefix.len() < 18 {
        return if at_end {
            Err(at!(BitmapError::UnexpectedEof))
        } else {
            Ok(None)
        };
    }
    let file_size_field = u32::from_le_bytes([prefix[2], prefix[3], prefix[4], prefix[5]]);
    let hsize = u32::from_le_bytes([prefix[10], prefix[11], prefix[12], prefix[13]]);
    let ihsize = u32::from_le_bytes([prefix[14], prefix[15], prefix[16], prefix[17]]);
    if !is_short_os2_header(ihsize) && !matches!(ihsize, 12 | 40 | 52 | 56 | 64 | 108 | 124) {
        return Err(at!(BitmapError::InvalidHeader(alloc::format!(
            "unknown BMP info header size: {ihsize}"
        ))));
    }
    // Need the full header + offset before committing; if a valid prefix is
    // shorter than `hsize`, ask for more bytes (unless at EOF).
    let need_prefix = (14usize)
        .saturating_add(ihsize as usize)
        .max(hsize as usize);
    if !at_end && prefix.len() < need_prefix {
        // Still validate obviously invalid header sizes early.
        if ihsize.saturating_add(14) > hsize {
            return Err(at!(BitmapError::InvalidHeader(
                "invalid BMP header size".into()
            )));
        }
        return Ok(None);
    }

    let max_pixels = limits
        .and_then(|l| l.max_pixels)
        .unwrap_or(crate::limits::DEFAULT_MAX_PIXELS);
    let mut dec = BmpDecoderState::new(prefix, permissiveness, max_pixels, alloc_pref);
    let effective_total = total_len.or(if at_end {
        Some(prefix.len() as u64)
    } else {
        None
    });
    match dec.decode_headers_inner(false, effective_total) {
        Ok(()) => {}
        Err(e) if !at_end && matches!(e.error(), BitmapError::UnexpectedEof) => return Ok(None),
        Err(e) => return Err(e),
    }

    // Ensure the full palette (not silently zero-padded by read_fixed_bytes_or_zero)
    // and pixel data offset were actually inside `prefix` before streaming.
    let palette_end = if dec.pix_fmt == BmpPixelFormat::Pal8 {
        let entry_size = if dec.ihsize == 12 { 3 } else { 4 };
        (14usize + dec.ihsize as usize)
            .saturating_add(dec.palette_numbers.saturating_mul(entry_size))
    } else {
        0
    };
    let data_offset = dec.bytes.pos.max(palette_end);
    if !at_end && prefix.len() < data_offset {
        return Ok(None);
    }

    let width = dec.width as u32;
    let height = dec.height as u32;
    crate::limits::check_dimensions(width, height, limits)?;
    let output_size = dec.output_buf_size()?;
    crate::limits::check_output_size(output_size, limits)?;

    let in_stride = dec
        .width_times(usize::from(dec.depth))?
        .checked_add(31)
        .map(|v| (v / 8) & !3usize)
        .ok_or_else(|| at!(BitmapError::DimensionsTooLarge { width, height }))?;

    let is_uncompressed = matches!(dec.comp, BmpCompression::Rgb | BmpCompression::Bitfields);
    let required_total =
        (data_offset as u64).checked_add((in_stride as u64).saturating_mul(u64::from(height)));
    let strict_file_size_unresolved = permissiveness == BmpPermissiveness::Strict
        && file_size_field != 0
        && effective_total.is_none();
    let total_covers_body = match (effective_total, required_total) {
        (Some(t), Some(req)) => t >= req,
        (None, Some(_)) => !dec.flip_vertically,
        _ => false,
    };

    let can_stream_rows = permissiveness != BmpPermissiveness::Permissive
        && is_uncompressed
        && !strict_file_size_unresolved
        && total_covers_body;

    let mut rgb_bitfields = dec.rgb_bitfields;
    if (rgb_bitfields == [0; 4] || dec.comp != BmpCompression::Bitfields) && dec.depth == 16 {
        rgb_bitfields = [31 << 10, 31 << 5, 31, 31];
    }

    let expand_buf = if can_stream_rows && matches!(dec.depth, 1 | 2 | 4) {
        let width_bytes = dec
            .width
            .checked_add(7)
            .map(|v| (v >> 3) << 3)
            .ok_or_else(|| at!(BitmapError::DimensionsTooLarge { width, height }))?;
        alloc_util::alloc_zeroed(alloc_pref, false, width_bytes * 3)?
    } else {
        Vec::new()
    };

    let header = dec.to_header(false, stop)?;
    Ok(Some(BmpStripPlan {
        header,
        data_offset,
        in_stride,
        bottom_up: dec.flip_vertically,
        can_stream_rows,
        width: dec.width,
        depth: dec.depth,
        pix_fmt: dec.pix_fmt,
        comp: dec.comp,
        rgb_bitfields,
        palette: dec.palette,
        palette_numbers: dec.palette_numbers,
        is_alpha: dec.is_alpha,
        validate_palette: permissiveness != BmpPermissiveness::Permissive,
        expand_buf,
    }))
}

#[cfg(feature = "zencodec")]
impl BmpStripPlan {
    /// Decode `n` uncompressed BMP rows from `src` (in file order, exact
    /// `n * in_stride` bytes) directly into `dst` (in display order).
    pub(crate) fn decode_strip_into(
        &mut self,
        src: &[u8],
        n: u32,
        dst: &mut zenpixels::PixelViewMut<'_>,
        stop: &dyn Stop,
    ) -> crate::Result<()> {
        let in_stride = self.in_stride;
        let out_bpp = self.pix_fmt.bytes_per_pixel();
        let out_row_bytes = self.width * out_bpp;

        for file_r in 0..n as usize {
            if file_r % 16 == 0 {
                stop.check().map_err(|r| at!(BitmapError::from(r)))?;
            }
            let src_row = &src[file_r * in_stride..(file_r + 1) * in_stride];
            let display_r = if self.bottom_up {
                n - 1 - file_r as u32
            } else {
                file_r as u32
            };
            let dst_row = &mut dst.row_mut(display_r)[..out_row_bytes];
            self.decode_row_into(src_row, dst_row)?;
        }
        Ok(())
    }

    fn decode_row_into(&mut self, src_row: &[u8], dst_row: &mut [u8]) -> crate::Result<()> {
        match self.depth {
            8 if self.pix_fmt == BmpPixelFormat::Pal8 => {
                self.expand_palette_row(&src_row[..self.width], dst_row)
            }
            8 => {
                // Gray8
                dst_row.copy_from_slice(&src_row[..self.width]);
                Ok(())
            }
            24 => {
                let row_bytes = self.width * 3;
                dst_row.copy_from_slice(&src_row[..row_bytes]);
                crate::swizzle::swap_rb_3(dst_row);
                Ok(())
            }
            32 if self.rgb_bitfields == [0; 4] || self.comp != BmpCompression::Bitfields => {
                crate::swizzle::swap_rb_4_into(&src_row[..self.width * 4], dst_row);
                if self.comp == BmpCompression::Bitfields {
                    for pixel in dst_row.as_chunks_mut::<4>().0 {
                        pixel[3] = 255;
                    }
                }
                Ok(())
            }
            16 | 32 if self.pix_fmt == BmpPixelFormat::Rgba16 => {
                let masks = self.rgb_bitfields;
                let in_px = usize::from(self.depth / 8);
                for (x, px) in dst_row.as_chunks_mut::<8>().0.iter_mut().enumerate() {
                    let off = x * in_px;
                    let v = if in_px == 4 {
                        u32::from_le_bytes([
                            src_row[off],
                            src_row[off + 1],
                            src_row[off + 2],
                            src_row[off + 3],
                        ])
                    } else {
                        u32::from(u16::from_le_bytes([src_row[off], src_row[off + 1]]))
                    };
                    for (c, &m) in masks.iter().enumerate() {
                        let w = if c == 3 && m == 0 {
                            u16::MAX
                        } else {
                            bitfield_to_u16(v, m)
                        };
                        px[2 * c..2 * c + 2].copy_from_slice(&w.to_ne_bytes());
                    }
                }
                Ok(())
            }
            16 | 32 => {
                let [mr, mg, mb, ma] = self.rgb_bitfields;
                let rshift = (32u32.wrapping_sub(mr.leading_zeros())).wrapping_sub(8) as i32;
                let gshift = (32u32.wrapping_sub(mg.leading_zeros())).wrapping_sub(8) as i32;
                let bshift = (32u32.wrapping_sub(mb.leading_zeros())).wrapping_sub(8) as i32;
                let ashift = (32u32.wrapping_sub(ma.leading_zeros())).wrapping_sub(8) as i32;
                let rcount = mr.count_ones();
                let gcount = mg.count_ones();
                let bcount = mb.count_ones();
                let acount = ma.count_ones();
                let in_px = usize::from(self.depth / 8);
                let out_bpp = self.pix_fmt.bytes_per_pixel();

                for (x, a) in dst_row.chunks_exact_mut(out_bpp).enumerate() {
                    let off = x * in_px;
                    let v = if in_px == 4 {
                        u32::from_le_bytes([
                            src_row[off],
                            src_row[off + 1],
                            src_row[off + 2],
                            src_row[off + 3],
                        ])
                    } else {
                        u32::from(u16::from_le_bytes([src_row[off], src_row[off + 1]]))
                    };
                    a[0] = shift_signed(v & mr, rshift, rcount) as u8;
                    a[1] = shift_signed(v & mg, gshift, gcount) as u8;
                    a[2] = shift_signed(v & mb, bshift, bcount) as u8;
                    if a.len() > 3 {
                        a[3] = if ma == 0 {
                            255
                        } else {
                            shift_signed(v & ma, ashift, acount) as u8
                        };
                    }
                }
                Ok(())
            }
            1 | 2 | 4 => {
                let in_width_bytes = (self.width * usize::from(self.depth)).div_ceil(8);
                expand_bits_to_byte(
                    self.depth as usize,
                    true,
                    &src_row[..in_width_bytes],
                    &mut self.expand_buf,
                );
                let indices = &self.expand_buf[..self.width];
                if self.is_alpha {
                    for (&pal_byte, chunk) in indices
                        .iter()
                        .zip(dst_row.as_chunks_mut::<4>().0.iter_mut())
                    {
                        let idx = usize::from(pal_byte);
                        if self.validate_palette && idx >= self.palette_numbers {
                            return Err(at!(BitmapError::InvalidData(alloc::format!(
                                "palette index {idx} out of range (palette has {} entries)",
                                self.palette_numbers
                            ))));
                        }
                        let e = self.palette[idx];
                        chunk[0] = e.red;
                        chunk[1] = e.green;
                        chunk[2] = e.blue;
                        chunk[3] = e.alpha;
                    }
                } else {
                    for (&pal_byte, chunk) in indices
                        .iter()
                        .zip(dst_row.as_chunks_mut::<3>().0.iter_mut())
                    {
                        let idx = usize::from(pal_byte);
                        if self.validate_palette && idx >= self.palette_numbers {
                            return Err(at!(BitmapError::InvalidData(alloc::format!(
                                "palette index {idx} out of range (palette has {} entries)",
                                self.palette_numbers
                            ))));
                        }
                        let e = self.palette[idx];
                        chunk[0] = e.red;
                        chunk[1] = e.green;
                        chunk[2] = e.blue;
                    }
                }
                Ok(())
            }
            d => Err(at!(BitmapError::UnsupportedVariant(
                UnsupportedKind::Type,
                alloc::format!("unhandled BMP bit depth: {d}")
            ))),
        }
    }

    fn expand_palette_row(&self, indices: &[u8], dst_row: &mut [u8]) -> crate::Result<()> {
        if self.is_alpha {
            for (&pal_byte, chunk) in indices
                .iter()
                .zip(dst_row.as_chunks_mut::<4>().0.iter_mut())
            {
                let idx = usize::from(pal_byte);
                if self.validate_palette && idx >= self.palette_numbers {
                    return Err(at!(BitmapError::InvalidData(alloc::format!(
                        "palette index {idx} out of range (palette has {} entries)",
                        self.palette_numbers
                    ))));
                }
                let e = self.palette[idx];
                chunk[0] = e.red;
                chunk[1] = e.green;
                chunk[2] = e.blue;
                chunk[3] = e.alpha;
            }
        } else {
            for (&pal_byte, chunk) in indices
                .iter()
                .zip(dst_row.as_chunks_mut::<3>().0.iter_mut())
            {
                let idx = usize::from(pal_byte);
                if self.validate_palette && idx >= self.palette_numbers {
                    return Err(at!(BitmapError::InvalidData(alloc::format!(
                        "palette index {idx} out of range (palette has {} entries)",
                        self.palette_numbers
                    ))));
                }
                let e = self.palette[idx];
                chunk[0] = e.red;
                chunk[1] = e.green;
                chunk[2] = e.blue;
            }
        }
        Ok(())
    }
}
