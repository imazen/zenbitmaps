//! # zenbitmaps
//!
//! PNM/PAM/PFM, BMP, farbfeld, QOI, TGA, and Radiance HDR image format decoder and encoder.
//!
//! Reference bitmap formats for codec testing and apples-to-apples comparisons.
//! `no_std` compatible (with `alloc`), `forbid(unsafe_code)`, panic-free.
//!
//! ## Quick Start
//!
//! Enable the `pnm` feature for this example.
//!
//! ```
//! # #[cfg(feature = "pnm")]
//! # {
//! use zenbitmaps::{PnmTransfer, PnmVariant, Unstoppable, decode_pnm_raster, encode_pnm_variant};
//! use zenpixels::{PixelFormat, PixelView};
//!
//! let samples = [255u8, 0, 0, 0, 255, 0];
//! let format = PixelFormat::RGB8_SRGB;
//! let view = PixelView::from_bytes(&samples, 2, 1, &format)?;
//! let encoded = encode_pnm_variant(view, PnmVariant::BinaryPpm, Unstoppable)?;
//! let decoded = decode_pnm_raster(&encoded, PnmTransfer::Srgb, None, Unstoppable)?;
//! assert_eq!(decoded.row(0), &samples);
//! # }
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! ## Format Detection
//!
//! [`detect_format()`] identifies the format from magic bytes without decoding:
//!
//! ```
//! # use zenbitmaps::*;
//! # let data = b"P6\n1 1\n255\n\0\0\0";
//! match detect_format(data) {
//!     Some(ImageFormat::Pnm) => { /* PGM, PPM, PAM, or PFM */ }
//!     Some(ImageFormat::Bmp) => { /* Windows bitmap */ }
//!     Some(ImageFormat::Farbfeld) => { /* farbfeld RGBA16 */ }
//!     None => { /* unknown format */ }
//!     _ => { /* future formats */ }
//! }
//! ```
//!
//! [`decode()`] uses this internally — you only need `detect_format()` if you
//! want to inspect the format before committing to a full decode.
//!
//! ## Zero-Copy Decoding
//!
//! For PNM files with maxval=255 (the common case), decoding returns a borrowed
//! slice into the input buffer — no allocation or copy needed. Formats that
//! require transformation (BMP row flip, farbfeld endian swap, etc.) allocate.
//!
//! Use `DecodeOutput::as_pixels()` for a zero-copy typed pixel view,
//! or `DecodeOutput::as_imgref()` for a zero-copy 2D view (with `imgref` feature):
//!
//! ```
//! # #[cfg(feature = "pnm")]
//! # {
//! # use zenbitmaps::*;
//! # use enough::Unstoppable;
//! # let data = encode_ppm(&[0u8; 12], 2, 2, PixelLayout::Rgb8, Unstoppable).unwrap();
//! let decoded = decode(&data, Unstoppable)?;
//! // Zero-copy reinterpret as typed pixels
//! # #[cfg(feature = "rgb")]
//! let pixels: &[RGB8] = decoded.as_pixels()?;
//! // Zero-copy 2D view (no allocation)
//! # #[cfg(feature = "imgref")]
//! let img: imgref::ImgRef<'_, RGB8> = decoded.as_imgref()?;
//! # }
//! # Ok::<(), zenbitmaps::At<zenbitmaps::BitmapError>>(())
//! ```
//!
//! ## BGRA Pipeline
//!
//! BMP files store pixels in BGR/BGRA order. Use `decode_bmp_native()` to
//! skip the BGR→RGB swizzle and work in native byte order:
//!
//! ```ignore
//! // Requires the `bmp` and `pnm` features.
//! use zenbitmaps::*;
//! use enough::Unstoppable;
//! let decoded = decode_bmp_native(bmp_data, Unstoppable)?;
//! // decoded.layout is Bgr8, Bgra8, or Gray8
//! // Encode to PAM or farbfeld — swizzle happens automatically
//! let pam = encode_pam(decoded.pixels(), decoded.width, decoded.height,
//!                      decoded.layout, Unstoppable)?;
//! ```
//!
//! All encoders accept BGR/BGRA input and swizzle to the target format's
//! channel order automatically.
//!
//! ## Supported Formats
//!
//! ### PNM family (`pnm` feature)
//! - **P5** (PGM binary) — grayscale, 8-bit and 16-bit
//! - **P6** (PPM binary) — RGB, 8-bit and 16-bit
//! - **P7** (PAM) — arbitrary channels (grayscale, RGB, RGBA), 8-bit and 16-bit
//! - **PFM** — floating-point grayscale and RGB (32-bit float per channel)
//!
//! ### Farbfeld (`farbfeld` feature)
//! - RGBA 16-bit per channel
//! - Auto-detected by [`decode()`] via `"farbfeld"` magic
//!
//! ### BMP (`bmp` feature, opt-in)
//! - All standard bit depths: 1, 2, 4, 8, 16, 24, 32
//! - Compression: uncompressed, RLE4, RLE8, BITFIELDS
//! - Palette expansion, bottom-up/top-down, grayscale detection
//! - `BmpPermissiveness` levels: Strict, Standard, Permissive
//! - Auto-detected by [`decode()`] via `"BM"` magic
//!
//! ### QOI (`qoi` feature, opt-in)
//! - RGB8 and RGBA8, lossless
//! - Row-level streaming decode and encode
//! - Auto-detected by [`decode()`] via `"qoif"` magic
//!
//! ### TGA (`tga` feature, opt-in)
//! - Uncompressed and RLE-compressed (types 1-3, 9-11)
//! - True color (15/16/24/32-bit), grayscale, color-mapped
//! - All image origins (top/bottom, left/right)
//! - Auto-detected by [`decode()`] via a header heuristic (TGA has no magic bytes)
//!
//! ### Radiance HDR (`hdr` feature, opt-in)
//! - RGBE format with new-style per-channel RLE
//! - Decodes to `RgbF32` (linear float); encodes from `RgbF32` or `Rgb8`
//! - Auto-detected by [`decode()`] via `"#?RADIANCE"` / `"#?RGBE"` magic
//!
//! ## Cooperative Cancellation
//!
//! Every function takes a `stop` parameter implementing [`enough::Stop`].
//! Pass [`Unstoppable`] when you don't need cancellation. For server use,
//! pass a token that checks a shutdown flag — decode/encode will bail out
//! promptly via [`BitmapError::Cancelled`].
//!
//! ## Resource Limits
//!
//! ```
//! # #[cfg(feature = "pnm")]
//! # {
//! # use zenbitmaps::*;
//! # use enough::Unstoppable;
//! let limits = Limits {
//!     max_width: Some(4096),
//!     max_height: Some(4096),
//!     max_pixels: Some(16_000_000),
//!     max_memory_bytes: Some(64 * 1024 * 1024),
//!     ..Default::default()
//! };
//! # let data = encode_ppm(&[0u8; 3], 1, 1, PixelLayout::Rgb8, Unstoppable).unwrap();
//! let decoded = decode_with_limits(&data, &limits, Unstoppable)?;
//! # }
//! # Ok::<(), zenbitmaps::At<zenbitmaps::BitmapError>>(())
//! ```
//!
//! ## Credits
//!
//! - PNM: draws from [zune-ppm](https://github.com/etemesi254/zune-image)
//!   by Caleb Etemesi (MIT/Apache-2.0/Zlib)
//! - BMP: forked from [zune-bmp](https://github.com/etemesi254/zune-image) 0.5.2
//!   by Caleb Etemesi (MIT/Apache-2.0/Zlib)
//! - Farbfeld: forked from [zune-farbfeld](https://github.com/etemesi254/zune-image) 0.5.2
//!   by Caleb Etemesi (MIT/Apache-2.0/Zlib)

#![cfg_attr(not(feature = "std"), no_std)]
#![forbid(unsafe_code)]

extern crate alloc;

// Register this crate with whereat so `at!`-captured error traces carry a
// GitHub source link (repository + commit) alongside the file:line location.
whereat::define_at_crate_info!();

#[cfg(feature = "rgb")]
use rgb::AsPixels as _;
#[cfg(all(feature = "rgb", any(feature = "pnm", feature = "bmp")))]
use rgb::ComponentBytes as _;
use whereat::at;

#[cfg(any(
    test,
    feature = "pnm",
    feature = "farbfeld",
    feature = "bmp",
    feature = "qoi",
    feature = "tga",
    feature = "hdr"
))]
mod alloc_util;
mod decode;
mod error;
mod limits;
mod pixel;
#[cfg(any(
    test,
    feature = "pnm",
    feature = "bmp",
    feature = "qoi",
    feature = "tga"
))]
mod swizzle;

#[cfg(feature = "pnm")]
mod pnm;

#[cfg(feature = "farbfeld")]
mod farbfeld;

#[cfg(feature = "hdr")]
mod hdr;

#[cfg(feature = "tga")]
mod tga;

#[cfg(feature = "qoi")]
mod qoi;

#[cfg(feature = "bmp")]
mod bmp;

#[cfg(any(feature = "ico", feature = "dib-png", feature = "dib-jpeg"))]
mod embedded;

/// Multi-image Windows icon containers.
#[cfg(feature = "ico")]
pub mod ico;

/// Windows JPEG and PNG bitmap payloads.
#[cfg(any(feature = "dib-png", feature = "dib-jpeg"))]
pub mod dib;

#[cfg(feature = "rgb")]
mod pixel_traits;

#[cfg(all(
    feature = "zencodec",
    any(
        feature = "pnm",
        feature = "farbfeld",
        feature = "bmp",
        feature = "hdr",
        feature = "qoi",
        feature = "tga",
    ),
))]
mod codec;
#[cfg(all(
    feature = "inventory",
    any(
        feature = "pnm",
        feature = "farbfeld",
        feature = "bmp",
        feature = "hdr",
        feature = "qoi",
        feature = "tga",
    ),
))]
mod inventory;

// zennode node definitions — disabled until zennode is published to crates.io
// #[cfg(feature = "zennode")]
// pub mod zennode_defs;

pub use decode::DecodeOutput;
pub use enough::{Stop, Unstoppable};
pub use error::{BitmapError, Result, UnsupportedKind};
pub use limits::Limits;
pub use pixel::{ImageFormat, PixelLayout};
/// Re-export of [`whereat::At`] so callers can name the public error type
/// `At<BitmapError>` without depending on `whereat` directly.
pub use whereat::At;

#[cfg(feature = "bmp")]
pub use bmp::{BmpMetadata, BmpPermissiveness};

#[cfg(feature = "bmp")]
pub use bmp::array::{BmpArray, BmpArrayEntry, encode_bmp_array};

#[cfg(feature = "rgb")]
pub use pixel_traits::{DecodePixel, EncodePixel};

#[cfg(all(feature = "zencodec", feature = "pnm"))]
pub use codec::{
    PnmDecodeJob, PnmDecoder, PnmDecoderConfig, PnmEncodeJob, PnmEncoder, PnmEncoderConfig,
    PnmRowEncoder,
};

#[cfg(all(feature = "zencodec", feature = "bmp"))]
pub use codec::{
    BmpDecodeJob, BmpDecoder, BmpDecoderConfig, BmpEncodeJob, BmpEncoder, BmpEncoderConfig,
    BmpRowEncoder,
};

#[cfg(all(feature = "zencodec", feature = "farbfeld"))]
pub use codec::{
    FarbfeldDecodeJob, FarbfeldDecoder, FarbfeldDecoderConfig, FarbfeldEncodeJob, FarbfeldEncoder,
    FarbfeldEncoderConfig, FarbfeldRowEncoder,
};

#[cfg(all(feature = "zencodec", feature = "qoi"))]
pub use codec::{
    QoiDecodeJob, QoiDecoder, QoiDecoderConfig, QoiEncodeJob, QoiEncoder, QoiEncoderConfig,
    QoiRowEncoder,
};

#[cfg(all(feature = "zencodec", feature = "hdr"))]
pub use codec::{
    HdrDecodeJob, HdrDecoder, HdrDecoderConfig, HdrEncodeJob, HdrEncoder, HdrEncoderConfig,
    HdrRowEncoder,
};

#[cfg(all(feature = "zencodec", feature = "tga"))]
pub use codec::{
    TgaDecodeJob, TgaDecoder, TgaDecoderConfig, TgaEncodeJob, TgaEncoder, TgaEncoderConfig,
    TgaRowEncoder,
};

// Re-export rgb pixel types for convenience
#[cfg(feature = "rgb")]
pub use rgb::RGB as Rgb;
#[cfg(feature = "rgb")]
pub use rgb::RGBA as Rgba;
#[cfg(feature = "rgb")]
pub use rgb::alt::BGR as Bgr;
#[cfg(feature = "rgb")]
pub use rgb::alt::BGRA as Bgra;

/// 8-bit RGB pixel.
#[cfg(feature = "rgb")]
pub type RGB8 = rgb::RGB<u8>;
/// 8-bit RGBA pixel.
#[cfg(feature = "rgb")]
pub type RGBA8 = rgb::RGBA<u8>;
/// 8-bit BGR pixel.
#[cfg(feature = "rgb")]
pub type BGR8 = rgb::alt::BGR<u8>;
/// 8-bit BGRA pixel.
#[cfg(feature = "rgb")]
pub type BGRA8 = rgb::alt::BGRA<u8>;

// ── Format detection ──────────────────────────────────────────────────

/// Detect image format from magic bytes.
///
/// Returns `None` if the data doesn't match any supported format's magic bytes.
/// Recognized formats: BMP (`BM`), farbfeld (`farbfeld`), QOI (`qoif`),
/// Radiance HDR (`#?RADIANCE`/`#?RGBE`), PNM (`P5`/`P6`/`P7`/`Pf`/`PF`), and TGA
/// (header heuristic + v2 footer, checked last since TGA has no magic bytes).
///
/// ```
/// use zenbitmaps::*;
///
/// assert_eq!(detect_format(b"P6 ..."), Some(ImageFormat::Pnm));
/// assert_eq!(detect_format(b"BM..."), Some(ImageFormat::Bmp));
/// assert_eq!(detect_format(b"farbfeld..."), Some(ImageFormat::Farbfeld));
/// assert_eq!(detect_format(b"unknown"), None);
/// ```
pub fn detect_format(data: &[u8]) -> Option<ImageFormat> {
    if data.len() >= 2 && data[0] == b'B' && data[1] == b'M' {
        return Some(ImageFormat::Bmp);
    }
    if data.len() >= 8 && &data[0..8] == b"farbfeld" {
        return Some(ImageFormat::Farbfeld);
    }
    if data.len() >= 4 && &data[0..4] == b"qoif" {
        return Some(ImageFormat::Qoi);
    }
    // Radiance HDR: starts with #?RADIANCE or #?RGBE
    if data.len() >= 10 && data.starts_with(b"#?RADIANCE") {
        return Some(ImageFormat::Hdr);
    }
    if data.len() >= 6 && data.starts_with(b"#?RGBE") {
        return Some(ImageFormat::Hdr);
    }
    // PNM magic: P followed by 1-7 (ASCII/binary PBM/PGM/PPM/PAM) or f/F (PFM).
    if data.len() >= 2 && data[0] == b'P' {
        match data[1] {
            b'1'..=b'7' | b'f' | b'F' => return Some(ImageFormat::Pnm),
            _ => {}
        }
    }

    // TGA: no reliable magic bytes, so this MUST be last.
    // TGA v2 footer ("TRUEVISION-XFILE.\0" at EOF-26) is checked first
    // as a definitive signal when the full file is available.
    if data.len() >= 18 {
        // Check TGA v2 footer if file is large enough (26 bytes from end)
        if data.len() >= 44 {
            let footer = &data[data.len() - 18..];
            if footer == b"TRUEVISION-XFILE.\0" {
                return Some(ImageFormat::Tga);
            }
        }

        let color_map_type = data[1];
        let image_type = data[2];
        let pixel_depth = data[16];
        let descriptor = data[17];
        let width = u16::from_le_bytes([data[12], data[13]]);
        let height = u16::from_le_bytes([data[14], data[15]]);
        let alpha_bits = descriptor & 0x0F;
        // Reserved descriptor bits 6-7 must be zero
        let reserved_ok = descriptor & 0xC0 == 0;
        // byte[0] is image ID length — must be reasonable (< 128 for safety)
        let id_length_ok = data[0] < 128;

        if reserved_ok
            && id_length_ok
            && matches!(image_type, 1 | 2 | 3 | 9 | 10 | 11)
            && color_map_type <= 1
            && width > 0
            && height > 0
        {
            // Validate pixel_depth per image type
            let depth_ok = match image_type {
                1 | 9 => matches!(pixel_depth, 8 | 16) && color_map_type == 1,
                2 | 10 => matches!(pixel_depth, 15 | 16 | 24 | 32),
                3 | 11 => pixel_depth == 8 || (pixel_depth, alpha_bits) == (16, 8),
                _ => false,
            };
            // A mapped pixel carries the palette entry's attributes.
            let attr_depth = if matches!(image_type, 1 | 9) {
                data[7]
            } else {
                pixel_depth
            };
            let alpha_ok = match (image_type, attr_depth) {
                (3 | 11, 16) => alpha_bits == 8,
                (_, 32) => alpha_bits <= 8,
                (_, 16) => alpha_bits <= 1,
                _ => alpha_bits == 0,
            };
            // For color-mapped images, validate color map depth
            let cmap_ok = if color_map_type == 1 {
                let cmap_depth = data[7];
                matches!(cmap_depth, 15 | 16 | 24 | 32)
            } else {
                true
            };
            if depth_ok && alpha_ok && cmap_ok {
                return Some(ImageFormat::Tga);
            }
        }
    }

    None
}

// ── Auto-detect decode (PNM, BMP, farbfeld from magic bytes) ─────────

/// Decode any supported format (auto-detected from magic bytes).
///
/// The corresponding Cargo feature must be enabled to decode a recognized format.
/// Zero-copy when possible — PNM with maxval=255 returns a borrowed slice.
pub fn decode(data: &[u8], stop: impl Stop) -> Result<DecodeOutput<'_>> {
    decode_dispatch(data, None, &stop)
}

/// Decode any supported format with resource limits.
pub fn decode_with_limits<'a>(
    data: &'a [u8],
    limits: &'a Limits,
    stop: impl Stop,
) -> Result<DecodeOutput<'a>> {
    decode_dispatch(data, Some(limits), &stop)
}

fn decode_dispatch<'a>(
    data: &'a [u8],
    limits: Option<&Limits>,
    stop: &dyn enough::Stop,
) -> Result<DecodeOutput<'a>> {
    #[cfg(not(any(
        feature = "pnm",
        feature = "farbfeld",
        feature = "bmp",
        feature = "hdr",
        feature = "qoi",
        feature = "tga",
    )))]
    let _ = (limits, stop);

    match detect_format(data) {
        Some(ImageFormat::Bmp) => {
            #[cfg(feature = "bmp")]
            return bmp::decode(data, limits, stop);
            #[cfg(not(feature = "bmp"))]
            return Err(at!(BitmapError::UnsupportedVariant(
                UnsupportedKind::Type,
                "BMP support requires the 'bmp' feature".into(),
            )));
        }
        Some(ImageFormat::Farbfeld) => {
            #[cfg(feature = "farbfeld")]
            return farbfeld::decode(data, limits, stop);
            #[cfg(not(feature = "farbfeld"))]
            return Err(at!(BitmapError::UnsupportedVariant(
                UnsupportedKind::Type,
                "Farbfeld support requires the 'farbfeld' feature".into(),
            )));
        }
        Some(ImageFormat::Qoi) => {
            #[cfg(feature = "qoi")]
            return qoi::decode(data, limits, stop);
            #[cfg(not(feature = "qoi"))]
            return Err(at!(BitmapError::UnsupportedVariant(
                UnsupportedKind::Type,
                "QOI support requires the 'qoi' feature".into(),
            )));
        }
        Some(ImageFormat::Pnm) => {
            #[cfg(feature = "pnm")]
            return pnm::decode(data, limits, stop);
            #[cfg(not(feature = "pnm"))]
            return Err(at!(BitmapError::UnsupportedVariant(
                UnsupportedKind::Type,
                "PNM support requires the 'pnm' feature".into(),
            )));
        }
        Some(ImageFormat::Hdr) => {
            #[cfg(feature = "hdr")]
            return hdr::decode(data, limits, stop);
            #[cfg(not(feature = "hdr"))]
            return Err(at!(BitmapError::UnsupportedVariant(
                UnsupportedKind::Type,
                "HDR support requires the 'hdr' feature".into(),
            )));
        }
        Some(ImageFormat::Tga) => {
            #[cfg(feature = "tga")]
            return tga::decode(data, limits, stop);
            #[cfg(not(feature = "tga"))]
            return Err(at!(BitmapError::UnsupportedVariant(
                UnsupportedKind::Type,
                "TGA support requires the 'tga' feature".into(),
            )));
        }
        None => Err(at!(BitmapError::UnrecognizedFormat)),
    }
}

// ── PNM encode ───────────────────────────────────────────────────────

#[cfg(feature = "pnm")]
pub use pnm::PamInfo;
#[cfg(feature = "pnm")]
pub use pnm::pfm::{PfmByteOrder, PfmOptions, PfmScaleConvention};

/// Encode a linear zenpixels float view with explicit PFM byte order and scale.
#[cfg(feature = "pnm")]
pub fn encode_pfm_view(
    pixels: zenpixels::PixelView<'_>,
    options: PfmOptions,
    stop: impl Stop,
) -> Result<alloc::vec::Vec<u8>> {
    pnm::pfm::encode_view(pixels, options, &stop)
}

/// Decode PFM to a linear zenpixels raster with an explicit scale convention.
#[cfg(feature = "pnm")]
pub fn decode_pfm_raster(
    data: &[u8],
    convention: PfmScaleConvention,
    limits: Option<&Limits>,
    stop: impl Stop,
) -> Result<zenpixels::PixelBuf> {
    let mut header = pnm::decode::parse_header(data)?;
    if header.format != pnm::PnmFormat::Pfm {
        return Err(at!(BitmapError::UnrecognizedFormat));
    }
    header.pfm_convention = convention;
    pnm::decode_with_header(
        data,
        &header,
        limits,
        alloc_util::AllocPref::CodecDefault,
        &stop,
    )?
    .into_pixel_buf()
    .map_err(crate::decode::buffer_error)
}

#[cfg(feature = "pnm")]
pub use pnm::variants::{PnmIntegerOptions, PnmTransfer, PnmVariant};

/// Decode Netpbm with an explicit transfer interpretation for integer samples.
/// PFM remains linear.
#[cfg(feature = "pnm")]
pub fn decode_pnm_raster(
    data: &[u8],
    transfer: PnmTransfer,
    limits: Option<&Limits>,
    stop: impl Stop,
) -> Result<zenpixels::PixelBuf> {
    let decoded = pnm::decode(data, limits, &stop)?;
    let format = pnm::sample_format(decoded.layout, transfer);
    decoded
        .with_pixel_format(format)
        .into_pixel_buf()
        .map_err(crate::decode::buffer_error)
}

/// Decode exact integer P1 through P7 sample codes and return MAXVAL.
/// Interleaved codes use generic channels without transfer or normalization.
/// For PBM, one is black, matching the file representation.
#[cfg(feature = "pnm")]
pub fn decode_pnm_codes(
    data: &[u8],
    limits: Option<&Limits>,
    stop: impl Stop,
) -> Result<(zenpixels::PixelBuf, u16)> {
    if data.starts_with(b"P7") {
        let (info, pixels, _) = pnm::decode_pam_code_frame(data, limits, &stop)?;
        Ok((pixels, info.maxval()))
    } else {
        pnm::decode::decode_netpbm_codes(data, limits, &stop)
    }
}

/// Decode the first image of a binary Netpbm sequence and return the unused suffix.
///
/// P4, P5, P6 and P7 images may follow one another without separators. The
/// function stops exactly after the declared raster, even when its last
/// byte is whitespace. Call again with the returned suffix for the next image.
#[cfg(feature = "pnm")]
pub fn decode_pnm_next<'a>(
    data: &'a [u8],
    transfer: PnmTransfer,
    limits: Option<&Limits>,
    stop: impl Stop,
) -> Result<Option<(zenpixels::PixelBuf, &'a [u8])>> {
    if data.is_empty() {
        return Ok(None);
    }
    let header = pnm::decode::parse_header(data)?;
    if !matches!(data[1], b'4'..=b'7') {
        return Err(at!(BitmapError::UnsupportedVariant(
            UnsupportedKind::Type,
            "Netpbm sequences require binary P4 through P7 images".into()
        )));
    }
    crate::limits::check_dimensions(header.width, header.height, limits)?;
    let row_bytes = if data[1] == b'4' {
        Some((header.width as usize).div_ceil(8))
    } else {
        (header.width as usize).checked_mul(header.layout.bytes_per_pixel())
    };
    let end = row_bytes
        .and_then(|row| row.checked_mul(header.height as usize))
        .and_then(|raster| header.data_offset.checked_add(raster))
        .ok_or_else(|| {
            at!(BitmapError::DimensionsTooLarge {
                width: header.width,
                height: header.height
            })
        })?;
    let (frame, rest) = data
        .split_at_checked(end)
        .ok_or_else(|| at!(BitmapError::UnexpectedEof))?;
    let decoded = pnm::decode_with_header(
        frame,
        &header,
        limits,
        alloc_util::AllocPref::CodecDefault,
        &stop,
    )?;
    let format = pnm::sample_format(decoded.layout, transfer);
    let pixels = decoded
        .with_pixel_format(format)
        .into_pixel_buf()
        .map_err(crate::decode::buffer_error)?;
    Ok(Some((pixels, rest)))
}

/// Append a binary P4, P5, P6 or P7 image to a Netpbm sequence.
/// The destination stays intact on an encoding error.
#[cfg(feature = "pnm")]
pub fn append_pnm_frame(
    out: &mut alloc::vec::Vec<u8>,
    pixels: zenpixels::PixelView<'_>,
    variant: PnmVariant,
    options: PnmIntegerOptions,
    stop: impl Stop,
) -> Result<()> {
    if !matches!(
        variant,
        PnmVariant::PackedPbm | PnmVariant::BinaryPgm | PnmVariant::BinaryPpm | PnmVariant::Pam
    ) {
        return Err(at!(BitmapError::UnsupportedVariant(
            UnsupportedKind::Type,
            "Netpbm sequences require binary P4 through P7 images".into()
        )));
    }
    let encoded = encode_pnm_variant_with_options(pixels, variant, options, stop)?;
    out.try_reserve(encoded.len())
        .map_err(|_| at!(BitmapError::OutOfMemory("Netpbm sequence output".into())))?;
    out.extend_from_slice(&encoded);
    Ok(())
}

/// Encode normalized integer pixels using an explicit Netpbm file representation.
#[cfg(feature = "pnm")]
pub fn encode_pnm_variant_with_options(
    pixels: zenpixels::PixelView<'_>,
    variant: PnmVariant,
    options: PnmIntegerOptions,
    stop: impl Stop,
) -> Result<alloc::vec::Vec<u8>> {
    let writer = pnm::variants::VariantWriter::with_options(variant, pixels.format(), options)
        .ok_or_else(|| {
            at!(BitmapError::UnsupportedVariant(
                UnsupportedKind::Feature,
                "pixel format or MAXVAL does not match the selected Netpbm variant".into()
            ))
        })?;
    writer.encode(pixels, &stop)
}

/// Read a PAM header, including tuple types with no predefined color semantics.
/// The payload is not needed and no pixel storage is allocated.
#[cfg(feature = "pnm")]
pub fn inspect_pam(data: &[u8]) -> Result<PamInfo> {
    pnm::decode::parse_pam_info(data)
}

/// Decode PAM sample codes exactly and return their declared tuple metadata.
///
/// Generic channels store unnormalized codes in native byte order. For
/// depths above 255, each output row is a one-channel view of
/// `info.width() * info.depth()` codes in file order.
#[cfg(feature = "pnm")]
pub fn decode_pam_codes(
    data: &[u8],
    limits: Option<&Limits>,
    stop: impl Stop,
) -> Result<(PamInfo, zenpixels::PixelBuf)> {
    let (info, pixels, _) = pnm::decode_pam_code_frame(data, limits, &stop)?;
    Ok((info, pixels))
}

/// Decode the next PAM frame's exact codes and advance the sequence on success.
///
/// Empty input returns `None`. The cursor advances by the declared raster
/// length and supports any tuple interpretation and depth.
#[cfg(feature = "pnm")]
pub fn decode_pam_next_codes(
    data: &mut &[u8],
    limits: Option<&Limits>,
    stop: impl Stop,
) -> Result<Option<(PamInfo, zenpixels::PixelBuf)>> {
    if data.is_empty() {
        return Ok(None);
    }
    let (info, pixels, consumed) = pnm::decode_pam_code_frame(data, limits, &stop)?;
    *data = &data[consumed..];
    Ok(Some((info, pixels)))
}

/// Write unnormalized PAM sample codes from a generic U8 or U16 pixel view.
/// The supplied maximum determines the on-disk width. The tuple type may be empty.
#[cfg(feature = "pnm")]
pub fn encode_pam_codes(
    pixels: zenpixels::PixelView<'_>,
    maxval: u16,
    tuple_type: &str,
    stop: impl Stop,
) -> Result<alloc::vec::Vec<u8>> {
    pnm::encode_pam_codes(pixels, None, maxval, tuple_type, &stop)
}

/// Write PAM tuples from a one-channel view of exact U8 or U16 codes.
///
/// The image width is the number of codes in the view's row divided by
/// `depth`. Each row must contain a whole number of tuples.
#[cfg(feature = "pnm")]
pub fn encode_pam_code_rows(
    codes: zenpixels::PixelView<'_>,
    depth: u32,
    maxval: u16,
    tuple_type: &str,
    stop: impl Stop,
) -> Result<alloc::vec::Vec<u8>> {
    pnm::encode_pam_codes(codes, Some(depth), maxval, tuple_type, &stop)
}

/// Encode a zenpixels view as plain PBM/PGM/PPM or packed PBM.
///
/// Pass sRGB Gray8/Gray16 for PBM or PGM and sRGB RGB8/RGB16 for PPM.
/// PBM requires every sample to be either black (zero) or full-scale white.
#[cfg(feature = "pnm")]
pub fn encode_pnm_variant(
    pixels: zenpixels::PixelView<'_>,
    variant: PnmVariant,
    stop: impl Stop,
) -> Result<alloc::vec::Vec<u8>> {
    pnm::variants::encode(pixels, variant, &stop)
}

/// Encode pixels as PPM (P6, binary RGB).
#[cfg(feature = "pnm")]
pub fn encode_ppm(
    pixels: &[u8],
    width: u32,
    height: u32,
    layout: PixelLayout,
    stop: impl Stop,
) -> Result<alloc::vec::Vec<u8>> {
    pnm::encode(pixels, width, height, layout, pnm::PnmFormat::Ppm, &stop)
}

/// Encode pixels as PGM (P5, binary grayscale).
#[cfg(feature = "pnm")]
pub fn encode_pgm(
    pixels: &[u8],
    width: u32,
    height: u32,
    layout: PixelLayout,
    stop: impl Stop,
) -> Result<alloc::vec::Vec<u8>> {
    pnm::encode(pixels, width, height, layout, pnm::PnmFormat::Pgm, &stop)
}

/// Encode pixels as PAM (P7, arbitrary channels).
#[cfg(feature = "pnm")]
pub fn encode_pam(
    pixels: &[u8],
    width: u32,
    height: u32,
    layout: PixelLayout,
    stop: impl Stop,
) -> Result<alloc::vec::Vec<u8>> {
    pnm::encode(pixels, width, height, layout, pnm::PnmFormat::Pam, &stop)
}

/// Encode pixels as PFM (floating-point).
#[cfg(feature = "pnm")]
pub fn encode_pfm(
    pixels: &[u8],
    width: u32,
    height: u32,
    layout: PixelLayout,
    stop: impl Stop,
) -> Result<alloc::vec::Vec<u8>> {
    pnm::encode(pixels, width, height, layout, pnm::PnmFormat::Pfm, &stop)
}

// ── Farbfeld encode/decode ────────────────────────────────────────────

/// Decode farbfeld data to pixels.
///
/// Also auto-detected by [`decode()`] via the `"farbfeld"` magic bytes.
/// Output layout is always [`PixelLayout::Rgba16`].
#[cfg(feature = "farbfeld")]
pub fn decode_farbfeld(data: &[u8], stop: impl Stop) -> Result<DecodeOutput<'_>> {
    farbfeld::decode(data, None, &stop)
}

/// Decode farbfeld with resource limits.
#[cfg(feature = "farbfeld")]
pub fn decode_farbfeld_with_limits<'a>(
    data: &'a [u8],
    limits: &'a Limits,
    stop: impl Stop,
) -> Result<DecodeOutput<'a>> {
    farbfeld::decode(data, Some(limits), &stop)
}

/// Encode pixels as farbfeld.
///
/// Accepts `Rgba16` (direct), `Rgba8` (expand via val*257),
/// `Rgb8` (expand + alpha=65535), or `Gray8` (expand to RGBA).
#[cfg(feature = "farbfeld")]
pub fn encode_farbfeld(
    pixels: &[u8],
    width: u32,
    height: u32,
    layout: PixelLayout,
    stop: impl Stop,
) -> Result<alloc::vec::Vec<u8>> {
    farbfeld::encode(pixels, width, height, layout, &stop)
}

// ── TGA encode/decode ────────────────────────────────────────────────

/// Decode TGA data to pixels.
///
/// Also auto-detected by [`decode()`] via header heuristics (TGA has no magic bytes).
/// Output layout is [`PixelLayout::Rgb8`], [`PixelLayout::Rgba8`], or [`PixelLayout::Gray8`].
#[cfg(feature = "tga")]
pub fn decode_tga(data: &[u8], stop: impl Stop) -> Result<DecodeOutput<'_>> {
    tga::decode(data, None, &stop)
}

/// Decode TGA with resource limits.
#[cfg(feature = "tga")]
pub fn decode_tga_with_limits<'a>(
    data: &'a [u8],
    limits: &'a Limits,
    stop: impl Stop,
) -> Result<DecodeOutput<'a>> {
    tga::decode(data, Some(limits), &stop)
}

#[cfg(feature = "tga")]
pub use tga::{TgaCompression, TgaDeveloperDirectory, TgaExtension};

/// Inspect the developer directory referenced by a TGA 2.0 footer.
#[cfg(feature = "tga")]
pub fn inspect_tga_developer(data: &[u8]) -> Result<Option<TgaDeveloperDirectory<'_>>> {
    tga::extension::inspect_developer(data)
}

/// Inspect the TGA 2.0 extension without decoding pixels.
#[cfg(feature = "tga")]
pub fn inspect_tga_extension(data: &[u8]) -> Result<Option<TgaExtension<'_>>> {
    tga::extension::inspect(data)
}

/// Decode TGA to a zenpixels raster, honoring extension gamma and alpha association.
#[cfg(feature = "tga")]
pub fn decode_tga_raster(
    data: &[u8],
    limits: Option<&Limits>,
    stop: impl Stop,
) -> Result<zenpixels::PixelBuf> {
    tga::decode_with_extension(data, limits, alloc_util::AllocPref::CodecDefault, &stop)?
        .into_pixel_buf()
        .map_err(|error| {
            let message = alloc::format!("{error}");
            at!(match error.error() {
                zenpixels::BufferError::AllocationFailed => BitmapError::OutOfMemory(message),
                _ => BitmapError::InvalidData(message),
            })
        })
}

#[cfg(feature = "tga")]
pub use tga::variants::{TgaInterleave, TgaMetadata, TgaOrigin, TgaWriteOptions};

/// Encode a truecolor or grayscale TGA, including RGB555 and ARGB1555 views.
#[cfg(feature = "tga")]
pub fn encode_tga_with_options(
    pixels: zenpixels::PixelView<'_>,
    options: TgaWriteOptions<'_>,
    stop: impl Stop,
) -> Result<alloc::vec::Vec<u8>> {
    tga::variants::encode(pixels, None, options, &stop)
}

/// Encode indexed TGA from exact U8 or U16 generic indices and a one-row palette.
/// `palette_start` is the first code represented by the palette.
#[cfg(feature = "tga")]
pub fn encode_tga_indexed(
    indices: zenpixels::PixelView<'_>,
    palette: zenpixels::PixelView<'_>,
    palette_start: u16,
    options: TgaWriteOptions<'_>,
    stop: impl Stop,
) -> Result<alloc::vec::Vec<u8>> {
    tga::variants::encode(indices, Some((palette, palette_start)), options, &stop)
}

/// Encode a zenpixels view as uncompressed or run-length encoded TGA.
///
/// Accepts Gray8, GrayAlpha8, RGB8, BGR8, RGBA8 and BGRA8 sRGB views.
/// View rows are supplied in display order. Alpha, when present, is straight.
#[cfg(feature = "tga")]
pub fn encode_tga_view(
    pixels: zenpixels::PixelView<'_>,
    compression: TgaCompression,
    stop: impl Stop,
) -> Result<alloc::vec::Vec<u8>> {
    let format = pixels.format();
    let layout = tga::native_layout(format)
        .filter(|layout| &layout.default_format() == format)
        .ok_or_else(|| {
            at!(BitmapError::UnsupportedVariant(
                UnsupportedKind::Feature,
                "TGA requires a native sRGB pixel format".into()
            ))
        })?;
    stop.check()
        .map_err(|reason| at!(BitmapError::from(reason)))?;
    let bytes = pixels.to_contiguous_bytes().map_err(|error| {
        let message = alloc::string::ToString::to_string(&error);
        match error.error() {
            zenpixels::BufferError::AllocationFailed => at!(BitmapError::OutOfMemory(message)),
            _ => at!(BitmapError::InvalidData(message)),
        }
    })?;
    tga::encode(
        &bytes,
        pixels.width(),
        pixels.height(),
        layout,
        compression,
        &stop,
    )
}

/// Encode pixels as TGA.
///
/// Accepts `Gray8`, `Rgb8`, `Rgba8`, `Bgr8`, `Bgra8` input layouts.
/// Writes uncompressed TGA with bottom-left origin.
#[cfg(feature = "tga")]
pub fn encode_tga(
    pixels: &[u8],
    width: u32,
    height: u32,
    layout: PixelLayout,
    stop: impl Stop,
) -> Result<alloc::vec::Vec<u8>> {
    tga::encode(
        pixels,
        width,
        height,
        layout,
        TgaCompression::Uncompressed,
        &stop,
    )
}

// ── HDR encode/decode ────────────────────────────────────────────────

/// Decode Radiance HDR data to pixels.
///
/// Also auto-detected by [`decode()`] via `#?RADIANCE` / `#?RGBE` magic.
/// Output layout is always [`PixelLayout::RgbF32`].
#[cfg(feature = "hdr")]
pub fn decode_hdr(data: &[u8], stop: impl Stop) -> Result<DecodeOutput<'_>> {
    hdr::decode(data, None, &stop)
}

/// Decode Radiance HDR with resource limits.
#[cfg(feature = "hdr")]
pub fn decode_hdr_with_limits<'a>(
    data: &'a [u8],
    limits: &'a Limits,
    stop: impl Stop,
) -> Result<DecodeOutput<'a>> {
    hdr::decode(data, Some(limits), &stop)
}

#[cfg(feature = "hdr")]
pub use hdr::decode::HdrReadOptions;

/// Decode Radiance into its native linear RGB or XYZ zenpixels raster.
#[cfg(feature = "hdr")]
pub fn decode_hdr_raster(
    data: &[u8],
    options: HdrReadOptions,
    limits: Option<&Limits>,
    stop: impl Stop,
) -> Result<zenpixels::PixelBuf> {
    let header = hdr::decode::parse_header_with_options(data, options)?;
    let bytes = hdr::decode_with_header(
        data,
        &header,
        limits,
        alloc_util::AllocPref::CodecDefault,
        &stop,
    )?;
    zenpixels::PixelBuf::from_bytes(bytes, header.width, header.height, header.pixel_format())
        .map_err(crate::decode::buffer_error)
}

/// Encode pixels as Radiance HDR (RGBE with new-style RLE).
///
/// Accepts `RgbF32` (3×f32) or `Rgb8` (converted via /255.0).
#[cfg(feature = "hdr")]
pub fn encode_hdr(
    pixels: &[u8],
    width: u32,
    height: u32,
    layout: PixelLayout,
    stop: impl Stop,
) -> Result<alloc::vec::Vec<u8>> {
    hdr::encode(pixels, width, height, layout, &stop)
}

#[cfg(feature = "hdr")]
pub use hdr::encode::{HdrCompression, HdrWriteOptions};

/// Write an explicitly configured Radiance image from a zenpixels view.
#[cfg(feature = "hdr")]
pub fn encode_hdr_view(
    pixels: zenpixels::PixelView<'_>,
    options: HdrWriteOptions<'_>,
    stop: impl Stop,
) -> Result<alloc::vec::Vec<u8>> {
    hdr::encode::encode_view(pixels, options, &stop)
}

// ── QOI encode/decode ────────────────────────────────────────────────

/// Decode QOI data to pixels.
///
/// Also auto-detected by [`decode()`] via the `"qoif"` magic bytes.
/// Output layout is [`PixelLayout::Rgb8`] or [`PixelLayout::Rgba8`].
#[cfg(feature = "qoi")]
pub fn decode_qoi(data: &[u8], stop: impl Stop) -> Result<DecodeOutput<'_>> {
    qoi::decode(data, None, &stop)
}

/// Decode QOI with resource limits.
#[cfg(feature = "qoi")]
pub fn decode_qoi_with_limits<'a>(
    data: &'a [u8],
    limits: &'a Limits,
    stop: impl Stop,
) -> Result<DecodeOutput<'a>> {
    qoi::decode(data, Some(limits), &stop)
}

/// Encode sRGB pixels as QOI.
///
/// Accepts `Rgb8`, `Rgba8`, `Bgr8`, `Bgra8` input layouts.
#[cfg(feature = "qoi")]
pub fn encode_qoi(
    pixels: &[u8],
    width: u32,
    height: u32,
    layout: PixelLayout,
    stop: impl Stop,
) -> Result<alloc::vec::Vec<u8>> {
    qoi::encode(pixels, width, height, layout, false, &stop)
}

/// Decode a complete QOI file, requiring a valid end marker and exact pixel count.
#[cfg(feature = "qoi")]
pub fn decode_qoi_strict<'a>(
    data: &'a [u8],
    limits: Option<&Limits>,
    stop: impl Stop,
) -> Result<DecodeOutput<'a>> {
    Ok(qoi::decode_with_header_and_alloc_pref(
        data,
        limits,
        alloc_util::AllocPref::CodecDefault,
        true,
        &stop,
    )?
    .0)
}

/// Encode a zenpixels view as QOI with its sRGB or linear-sRGB transfer flag.
/// Supports RGB/BGR and straight-alpha RGBA/BGRA with 8-bit samples.
#[cfg(feature = "qoi")]
pub fn encode_qoi_view(
    view: zenpixels::PixelView<'_>,
    stop: impl Stop,
) -> Result<alloc::vec::Vec<u8>> {
    use zenpixels::{AlphaMode, ChannelOrder, ColorSpace, SampleType};
    let unsupported = || {
        whereat::at!(BitmapError::UnsupportedVariant(
            crate::UnsupportedKind::Feature,
            "QOI requires 8-bit sRGB or linear-sRGB pixels".into()
        ))
    };
    let format = view.format();
    let layout = match (format.sample(), format.order(), format.alpha()) {
        (SampleType::U8, ChannelOrder::Rgb, AlphaMode::None) => PixelLayout::Rgb8,
        (SampleType::U8, ChannelOrder::Bgr, AlphaMode::None) => PixelLayout::Bgr8,
        (SampleType::U8, ChannelOrder::Rgba, AlphaMode::Straight) => PixelLayout::Rgba8,
        (SampleType::U8, ChannelOrder::Bgra, AlphaMode::Straight) => PixelLayout::Bgra8,
        _ => return Err(unsupported()),
    };
    if !format.packing().is_full() {
        return Err(unsupported());
    }
    let color = format.color().clone().with_alpha(AlphaMode::None);
    let linear = if color == ColorSpace::LINEAR_SRGB {
        true
    } else if color == ColorSpace::SRGB {
        false
    } else {
        return Err(unsupported());
    };
    stop.check()
        .map_err(|reason| whereat::at!(BitmapError::from(reason)))?;
    let bytes = view
        .to_contiguous_bytes()
        .map_err(crate::decode::buffer_error)?;
    qoi::encode(&bytes, view.width(), view.height(), layout, linear, &stop)
}

// ── BMP (auto-detected, or explicit) ─────────────────────────────────

#[cfg(feature = "bmp")]
pub use bmp::{BmpCalibration, BmpColorReference};

/// Read a calibrated or linked BMP color reference without loading a profile.
#[cfg(feature = "bmp")]
pub fn inspect_bmp_color_reference(
    data: &[u8],
    stop: impl Stop,
) -> Result<Option<BmpColorReference<'_>>> {
    #[cfg(any(feature = "dib-png", feature = "dib-jpeg"))]
    if let Some(reference) = dib::inspect_embedded_bmp_reference(data, &stop)? {
        return Ok(reference);
    }
    let header = bmp::decode::parse_bmp_header_with_stop(data, limits::DEFAULT_MAX_PIXELS, &stop)?;
    Ok(header.color.reference(data))
}

/// Resolve calibrated or linked BMP color through a caller-supplied ICC profile.
/// Never opens the file named in a linked profile. A missing profile leaves
/// ordinary BMP pixels untagged. Compressed DIBs require a resolved profile.
#[cfg(feature = "bmp")]
pub fn decode_bmp_resolving_color(
    data: &[u8],
    limits: Option<&Limits>,
    stop: impl Stop,
    resolve: impl FnOnce(BmpColorReference<'_>) -> Result<Option<alloc::sync::Arc<[u8]>>>,
) -> Result<zenpixels::PixelBuf> {
    #[cfg(any(feature = "dib-png", feature = "dib-jpeg"))]
    let resolve = {
        let mut resolver = Some(resolve);
        if let Some(pixels) =
            dib::decode_embedded_bmp_resolving(data, limits, &stop, |reference| {
                resolver.take().expect("resolver invoked at most once")(reference)
            })?
        {
            return Ok(pixels);
        }
        resolver.expect("unrecognized container leaves resolver available")
    };
    let (mut decoded, header) = bmp::decode_with_header_and_alloc_pref(
        data,
        limits,
        bmp::BmpPermissiveness::Standard,
        alloc_util::AllocPref::CodecDefault,
        &stop,
    )?;
    if let Some(reference) = header.color.reference(data)
        && let Some(profile) = resolve(reference)?
    {
        stop.check()
            .map_err(|reason| at!(BitmapError::from(reason)))?;
        let format = decoded.pixel_format();
        let gray = format.order().is_gray_family();
        let signature = if gray { b"GRAY" } else { b"RGB " };
        bmp::check_limits(limits, &header, profile.len())?;
        if profile.len() > bmp::color::MAX_ICC_BYTES
            || bmp::color::validated_profile(&profile, signature).map(<[u8]>::len)
                != Some(profile.len())
        {
            return Err(at!(BitmapError::InvalidData(
                "resolved BMP ICC does not match the decoded layout".into()
            )));
        }
        let intent = match reference {
            BmpColorReference::Calibrated(calibration) => calibration.intent(),
            BmpColorReference::Linked { intent, .. } => Some(intent),
        }
        .and_then(bmp::color::windows_intent)
        .unwrap_or_else(|| bmp::color::icc_intent(&profile));
        let color =
            zenpixels::ColorSpace::icc(profile, if gray { 1 } else { 3 }, format.alpha(), intent);
        let format = zenpixels::PixelFormat::new(format.layout(), color)
            .map_err(|error| at!(BitmapError::InvalidData(alloc::format!("{error}"))))?;
        decoded = decoded.with_pixel_format(format);
    }
    decoded
        .into_pixel_buf()
        .map_err(crate::decode::buffer_error)
}

/// Write a V4/V5 calibrated or linked-color BMP with RGB8 or straight RGBA8 samples.
/// The caller-provided reference describes the samples; no conversion is applied.
#[cfg(feature = "bmp")]
pub fn encode_bmp_color_reference(
    pixels: zenpixels::PixelView<'_>,
    reference: BmpColorReference<'_>,
    stop: impl Stop,
) -> Result<alloc::vec::Vec<u8>> {
    bmp::encode::encode_color_reference(pixels, reference, &stop)
}

#[cfg(feature = "bmp")]
pub use bmp::variants::{BmpIndexEncoding, BmpRasterOptions};

/// Encode a zenpixels RGB, RGBA or grayscale view with BMP raster options.
#[cfg(feature = "bmp")]
pub fn encode_bmp_view(
    pixels: zenpixels::PixelView<'_>,
    options: BmpRasterOptions,
    stop: impl Stop,
) -> Result<alloc::vec::Vec<u8>> {
    bmp::encode::encode_view(pixels, options, &stop)
}

/// Encode explicit U8 palette indices and a one-row RGB8 or BGR8 sRGB palette.
#[cfg(feature = "bmp")]
pub fn encode_bmp_indexed(
    indices: zenpixels::PixelView<'_>,
    palette: zenpixels::PixelView<'_>,
    encoding: BmpIndexEncoding,
    options: BmpRasterOptions,
    stop: impl Stop,
) -> Result<alloc::vec::Vec<u8>> {
    bmp::variants::encode_indexed(indices, palette, encoding, options, &stop)
}

/// Encode sRGB RGB or straight RGBA in a U16 or U32 bitfield pixel layout.
#[cfg(feature = "bmp")]
pub fn encode_bmp_bitfields(
    pixels: zenpixels::PixelView<'_>,
    options: BmpRasterOptions,
    stop: impl Stop,
) -> Result<alloc::vec::Vec<u8>> {
    bmp::variants::encode_bitfields(pixels, options, &stop)
}

/// Encode an OS/2 2.x BMP with 24-bit run-length compression.
#[cfg(feature = "bmp")]
pub fn encode_bmp_os2_rle24(
    pixels: zenpixels::PixelView<'_>,
    stop: impl Stop,
) -> Result<alloc::vec::Vec<u8>> {
    bmp::rle24::encode(pixels, &stop)
}

/// Encode a black-and-white Gray8 sRGB view using OS/2 Huffman compression.
#[cfg(feature = "bmp")]
pub fn encode_bmp_os2_huffman(
    pixels: zenpixels::PixelView<'_>,
    stop: impl Stop,
) -> Result<alloc::vec::Vec<u8>> {
    bmp::huffman::encode(pixels, &stop)
}

/// Probe BMP metadata without decoding pixels.
///
/// Returns resolution (DPI), pixel layout, dimensions, and color table
/// information from the BMP header. This is much faster than a full decode
/// when you only need metadata.
#[cfg(feature = "bmp")]
pub fn probe_bmp(data: &[u8]) -> Result<BmpMetadata> {
    bmp::probe(data)
}

/// Decode a BMP file to a zenpixels raster with its active color description.
#[cfg(feature = "bmp")]
pub fn decode_bmp_raster(
    data: &[u8],
    limits: Option<&Limits>,
    stop: impl Stop,
) -> Result<zenpixels::PixelBuf> {
    #[cfg(any(feature = "dib-png", feature = "dib-jpeg"))]
    {
        embedded::stop_check(&stop)?;
        if let Some(pixels) = dib::decode_embedded_bmp(data, limits, &stop)? {
            return Ok(pixels);
        }
    }
    bmp::decode(data, limits, &stop)?
        .into_pixel_buf()
        .map_err(decode::buffer_error)
}

/// Decode BMP data to pixels.
///
/// Also auto-detected by [`decode()`] via the `"BM"` magic bytes.
/// BMP always allocates (BGR→RGB conversion + row flip).
#[cfg(feature = "bmp")]
pub fn decode_bmp(data: &[u8], stop: impl Stop) -> Result<DecodeOutput<'_>> {
    bmp::decode(data, None, &stop)
}

/// Decode BMP with resource limits.
#[cfg(feature = "bmp")]
pub fn decode_bmp_with_limits<'a>(
    data: &'a [u8],
    limits: &'a Limits,
    stop: impl Stop,
) -> Result<DecodeOutput<'a>> {
    bmp::decode(data, Some(limits), &stop)
}

/// Decode BMP data in native byte order (BGR for 24-bit, BGRA for 32-bit).
///
/// Unlike [`decode_bmp`], this skips the BGR→RGB channel swizzle,
/// returning pixels in the BMP-native byte order. The output layout will be
/// [`PixelLayout::Bgr8`], [`PixelLayout::Bgra8`], or [`PixelLayout::Gray8`].
#[cfg(feature = "bmp")]
pub fn decode_bmp_native(data: &[u8], stop: impl Stop) -> Result<DecodeOutput<'_>> {
    bmp::decode_native(data, None, &stop)
}

/// Decode BMP in native byte order with resource limits.
#[cfg(feature = "bmp")]
pub fn decode_bmp_native_with_limits<'a>(
    data: &'a [u8],
    limits: &'a Limits,
    stop: impl Stop,
) -> Result<DecodeOutput<'a>> {
    bmp::decode_native(data, Some(limits), &stop)
}

/// Decode BMP with a specific permissiveness level.
///
/// - [`BmpPermissiveness::Strict`]: reject any spec violation
/// - [`BmpPermissiveness::Standard`]: default, reject corrupted files but
///   accept benign metadata errors (bad DPI, wrong file size field)
/// - [`BmpPermissiveness::Permissive`]: best-effort recovery (zero-pad
///   truncated files, clamp RLE overflows, accept unknown compression)
#[cfg(feature = "bmp")]
pub fn decode_bmp_permissive(
    data: &[u8],
    permissiveness: BmpPermissiveness,
    stop: impl Stop,
) -> Result<DecodeOutput<'_>> {
    bmp::decode_with_permissiveness(data, None, permissiveness, &stop)
}

/// Decode BMP with a specific permissiveness level and resource limits.
#[cfg(feature = "bmp")]
pub fn decode_bmp_permissive_with_limits<'a>(
    data: &'a [u8],
    permissiveness: BmpPermissiveness,
    limits: &'a Limits,
    stop: impl Stop,
) -> Result<DecodeOutput<'a>> {
    bmp::decode_with_permissiveness(data, Some(limits), permissiveness, &stop)
}

/// Encode pixels as 24-bit BMP (RGB, no alpha).
#[cfg(feature = "bmp")]
pub fn encode_bmp(
    pixels: &[u8],
    width: u32,
    height: u32,
    layout: PixelLayout,
    stop: impl Stop,
) -> Result<alloc::vec::Vec<u8>> {
    bmp::encode(pixels, width, height, layout, false, &stop)
}

/// Encode pixels as 32-bit BMP (RGBA with alpha).
#[cfg(feature = "bmp")]
pub fn encode_bmp_rgba(
    pixels: &[u8],
    width: u32,
    height: u32,
    layout: PixelLayout,
    stop: impl Stop,
) -> Result<alloc::vec::Vec<u8>> {
    bmp::encode(pixels, width, height, layout, true, &stop)
}

// ── Typed pixel API (rgb feature) ────────────────────────────────────

/// Auto-detect and decode a supported format to typed pixels.
#[cfg(feature = "rgb")]
pub fn decode_pixels<P: DecodePixel>(
    data: &[u8],
    stop: impl Stop,
) -> Result<(alloc::vec::Vec<P>, u32, u32)>
where
    [u8]: rgb::AsPixels<P>,
{
    let decoded = decode(data, stop)?;
    decoded_to_pixels(decoded)
}

/// Auto-detect and decode a supported format to typed pixels with resource limits.
#[cfg(feature = "rgb")]
pub fn decode_pixels_with_limits<P: DecodePixel>(
    data: &[u8],
    limits: &Limits,
    stop: impl Stop,
) -> Result<(alloc::vec::Vec<P>, u32, u32)>
where
    [u8]: rgb::AsPixels<P>,
{
    let decoded = decode_with_limits(data, limits, stop)?;
    decoded_to_pixels(decoded)
}

/// Decode BMP to typed pixels.
#[cfg(all(feature = "bmp", feature = "rgb"))]
pub fn decode_bmp_pixels<P: DecodePixel>(
    data: &[u8],
    stop: impl Stop,
) -> Result<(alloc::vec::Vec<P>, u32, u32)>
where
    [u8]: rgb::AsPixels<P>,
{
    let decoded = decode_bmp(data, stop)?;
    decoded_to_pixels(decoded)
}

/// Decode BMP to typed pixels with resource limits.
#[cfg(all(feature = "bmp", feature = "rgb"))]
pub fn decode_bmp_pixels_with_limits<P: DecodePixel>(
    data: &[u8],
    limits: &Limits,
    stop: impl Stop,
) -> Result<(alloc::vec::Vec<P>, u32, u32)>
where
    [u8]: rgb::AsPixels<P>,
{
    let decoded = decode_bmp_with_limits(data, limits, stop)?;
    decoded_to_pixels(decoded)
}

#[cfg(feature = "rgb")]
fn decoded_to_pixels<P: DecodePixel>(
    decoded: DecodeOutput<'_>,
) -> Result<(alloc::vec::Vec<P>, u32, u32)>
where
    [u8]: rgb::AsPixels<P>,
{
    if !decoded.layout.is_memory_compatible(P::layout()) {
        return Err(at!(BitmapError::LayoutMismatch {
            expected: P::layout(),
            actual: decoded.layout,
        }));
    }
    let pixels: &[P] = decoded.pixels().as_pixels();
    Ok((pixels.to_vec(), decoded.width, decoded.height))
}

// ── Typed pixel encode (rgb feature) ─────────────────────────────────

/// Encode typed pixels as PPM (P6).
#[cfg(feature = "rgb")]
#[cfg(feature = "pnm")]
pub fn encode_ppm_pixels<P: EncodePixel>(
    pixels: &[P],
    width: u32,
    height: u32,
    stop: impl Stop,
) -> Result<alloc::vec::Vec<u8>>
where
    [P]: rgb::ComponentBytes<u8>,
{
    encode_ppm(pixels.as_bytes(), width, height, P::layout(), stop)
}

/// Encode typed pixels as PGM (P5).
#[cfg(feature = "rgb")]
#[cfg(feature = "pnm")]
pub fn encode_pgm_pixels<P: EncodePixel>(
    pixels: &[P],
    width: u32,
    height: u32,
    stop: impl Stop,
) -> Result<alloc::vec::Vec<u8>>
where
    [P]: rgb::ComponentBytes<u8>,
{
    encode_pgm(pixels.as_bytes(), width, height, P::layout(), stop)
}

/// Encode typed pixels as PAM (P7).
#[cfg(feature = "rgb")]
#[cfg(feature = "pnm")]
pub fn encode_pam_pixels<P: EncodePixel>(
    pixels: &[P],
    width: u32,
    height: u32,
    stop: impl Stop,
) -> Result<alloc::vec::Vec<u8>>
where
    [P]: rgb::ComponentBytes<u8>,
{
    encode_pam(pixels.as_bytes(), width, height, P::layout(), stop)
}

/// Encode typed pixels as PFM (floating-point).
#[cfg(feature = "rgb")]
#[cfg(feature = "pnm")]
pub fn encode_pfm_pixels<P: EncodePixel>(
    pixels: &[P],
    width: u32,
    height: u32,
    stop: impl Stop,
) -> Result<alloc::vec::Vec<u8>>
where
    [P]: rgb::ComponentBytes<u8>,
{
    encode_pfm(pixels.as_bytes(), width, height, P::layout(), stop)
}

/// Encode typed pixels as 24-bit BMP.
#[cfg(all(feature = "bmp", feature = "rgb"))]
pub fn encode_bmp_pixels<P: EncodePixel>(
    pixels: &[P],
    width: u32,
    height: u32,
    stop: impl Stop,
) -> Result<alloc::vec::Vec<u8>>
where
    [P]: rgb::ComponentBytes<u8>,
{
    encode_bmp(pixels.as_bytes(), width, height, P::layout(), stop)
}

/// Encode typed pixels as 32-bit BMP (RGBA).
#[cfg(all(feature = "bmp", feature = "rgb"))]
pub fn encode_bmp_rgba_pixels<P: EncodePixel>(
    pixels: &[P],
    width: u32,
    height: u32,
    stop: impl Stop,
) -> Result<alloc::vec::Vec<u8>>
where
    [P]: rgb::ComponentBytes<u8>,
{
    encode_bmp_rgba(pixels.as_bytes(), width, height, P::layout(), stop)
}

// ── ImgVec/ImgRef API (imgref feature) ───────────────────────────────

/// Decode any PNM format to an [`imgref::ImgVec`].
#[cfg(feature = "imgref")]
pub fn decode_img<P: DecodePixel>(data: &[u8], stop: impl Stop) -> Result<imgref::ImgVec<P>>
where
    [u8]: rgb::AsPixels<P>,
{
    let (pixels, w, h) = decode_pixels::<P>(data, stop)?;
    Ok(imgref::ImgVec::new(pixels, w as usize, h as usize))
}

/// Decode any PNM format to an [`imgref::ImgVec`] with resource limits.
#[cfg(feature = "imgref")]
pub fn decode_img_with_limits<P: DecodePixel>(
    data: &[u8],
    limits: &Limits,
    stop: impl Stop,
) -> Result<imgref::ImgVec<P>>
where
    [u8]: rgb::AsPixels<P>,
{
    let (pixels, w, h) = decode_pixels_with_limits::<P>(data, limits, stop)?;
    Ok(imgref::ImgVec::new(pixels, w as usize, h as usize))
}

/// Decode BMP to an [`imgref::ImgVec`].
#[cfg(all(feature = "bmp", feature = "imgref"))]
pub fn decode_bmp_img<P: DecodePixel>(data: &[u8], stop: impl Stop) -> Result<imgref::ImgVec<P>>
where
    [u8]: rgb::AsPixels<P>,
{
    let (pixels, w, h) = decode_bmp_pixels::<P>(data, stop)?;
    Ok(imgref::ImgVec::new(pixels, w as usize, h as usize))
}

/// Decode BMP to an [`imgref::ImgVec`] with resource limits.
#[cfg(all(feature = "bmp", feature = "imgref"))]
pub fn decode_bmp_img_with_limits<P: DecodePixel>(
    data: &[u8],
    limits: &Limits,
    stop: impl Stop,
) -> Result<imgref::ImgVec<P>>
where
    [u8]: rgb::AsPixels<P>,
{
    let (pixels, w, h) = decode_bmp_pixels_with_limits::<P>(data, limits, stop)?;
    Ok(imgref::ImgVec::new(pixels, w as usize, h as usize))
}

/// Decode PNM into an existing [`imgref::ImgRefMut`] buffer.
///
/// The output buffer dimensions must match the decoded image exactly.
/// Handles arbitrary stride (row-by-row copy).
#[cfg(feature = "imgref")]
pub fn decode_into<P: DecodePixel>(
    data: &[u8],
    output: imgref::ImgRefMut<'_, P>,
    stop: impl Stop,
) -> Result<()>
where
    [u8]: rgb::AsPixels<P>,
{
    let decoded = decode(data, stop)?;
    copy_decoded_into(decoded, output)
}

/// Decode BMP into an existing [`imgref::ImgRefMut`] buffer.
#[cfg(all(feature = "bmp", feature = "imgref"))]
pub fn decode_bmp_into<P: DecodePixel>(
    data: &[u8],
    output: imgref::ImgRefMut<'_, P>,
    stop: impl Stop,
) -> Result<()>
where
    [u8]: rgb::AsPixels<P>,
{
    let decoded = decode_bmp(data, stop)?;
    copy_decoded_into(decoded, output)
}

#[cfg(feature = "imgref")]
fn copy_decoded_into<P: DecodePixel>(
    decoded: DecodeOutput<'_>,
    mut output: imgref::ImgRefMut<'_, P>,
) -> Result<()>
where
    [u8]: rgb::AsPixels<P>,
{
    if !decoded.layout.is_memory_compatible(P::layout()) {
        return Err(at!(BitmapError::LayoutMismatch {
            expected: P::layout(),
            actual: decoded.layout,
        }));
    }
    let out_w = output.width();
    let out_h = output.height();
    if decoded.width as usize != out_w || decoded.height as usize != out_h {
        return Err(at!(BitmapError::InvalidData(alloc::format!(
            "dimension mismatch: decoded {}x{}, output buffer {}x{}",
            decoded.width,
            decoded.height,
            out_w,
            out_h
        ))));
    }
    let src_pixels: &[P] = decoded.pixels().as_pixels();
    for (src_row, dst_row) in src_pixels.chunks_exact(out_w).zip(output.rows_mut()) {
        <[P]>::copy_from_slice(dst_row, src_row);
    }
    Ok(())
}

/// Encode an [`imgref::ImgRef`] as PPM (P6).
///
/// Handles arbitrary stride by copying row-by-row when needed.
#[cfg(feature = "imgref")]
#[cfg(feature = "pnm")]
pub fn encode_ppm_img<P: EncodePixel>(
    img: imgref::ImgRef<'_, P>,
    stop: impl Stop,
) -> Result<alloc::vec::Vec<u8>>
where
    [P]: rgb::ComponentBytes<u8>,
{
    let (bytes, w, h) = collect_img_bytes(img);
    encode_ppm(&bytes, w, h, P::layout(), stop)
}

/// Encode an [`imgref::ImgRef`] as PGM (P5).
#[cfg(feature = "imgref")]
#[cfg(feature = "pnm")]
pub fn encode_pgm_img<P: EncodePixel>(
    img: imgref::ImgRef<'_, P>,
    stop: impl Stop,
) -> Result<alloc::vec::Vec<u8>>
where
    [P]: rgb::ComponentBytes<u8>,
{
    let (bytes, w, h) = collect_img_bytes(img);
    encode_pgm(&bytes, w, h, P::layout(), stop)
}

/// Encode an [`imgref::ImgRef`] as PAM (P7).
#[cfg(feature = "imgref")]
#[cfg(feature = "pnm")]
pub fn encode_pam_img<P: EncodePixel>(
    img: imgref::ImgRef<'_, P>,
    stop: impl Stop,
) -> Result<alloc::vec::Vec<u8>>
where
    [P]: rgb::ComponentBytes<u8>,
{
    let (bytes, w, h) = collect_img_bytes(img);
    encode_pam(&bytes, w, h, P::layout(), stop)
}

/// Encode an [`imgref::ImgRef`] as PFM.
#[cfg(feature = "imgref")]
#[cfg(feature = "pnm")]
pub fn encode_pfm_img<P: EncodePixel>(
    img: imgref::ImgRef<'_, P>,
    stop: impl Stop,
) -> Result<alloc::vec::Vec<u8>>
where
    [P]: rgb::ComponentBytes<u8>,
{
    let (bytes, w, h) = collect_img_bytes(img);
    encode_pfm(&bytes, w, h, P::layout(), stop)
}

/// Encode an [`imgref::ImgRef`] as 24-bit BMP.
#[cfg(all(feature = "bmp", feature = "imgref"))]
pub fn encode_bmp_img<P: EncodePixel>(
    img: imgref::ImgRef<'_, P>,
    stop: impl Stop,
) -> Result<alloc::vec::Vec<u8>>
where
    [P]: rgb::ComponentBytes<u8>,
{
    let (bytes, w, h) = collect_img_bytes(img);
    encode_bmp(&bytes, w, h, P::layout(), stop)
}

/// Encode an [`imgref::ImgRef`] as 32-bit BMP (RGBA).
#[cfg(all(feature = "bmp", feature = "imgref"))]
pub fn encode_bmp_rgba_img<P: EncodePixel>(
    img: imgref::ImgRef<'_, P>,
    stop: impl Stop,
) -> Result<alloc::vec::Vec<u8>>
where
    [P]: rgb::ComponentBytes<u8>,
{
    let (bytes, w, h) = collect_img_bytes(img);
    encode_bmp_rgba(&bytes, w, h, P::layout(), stop)
}

/// Collect image rows into contiguous bytes, handling arbitrary stride.
#[cfg(all(feature = "imgref", any(feature = "pnm", feature = "bmp")))]
fn collect_img_bytes<P: EncodePixel>(img: imgref::ImgRef<'_, P>) -> (alloc::vec::Vec<u8>, u32, u32)
where
    [P]: rgb::ComponentBytes<u8>,
{
    let w = img.width();
    let h = img.height();
    if img.stride() == w {
        // Contiguous — single memcpy, no intermediate Vec<P>
        let pixels = &img.buf()[..w * h];
        (pixels.as_bytes().to_vec(), w as u32, h as u32)
    } else {
        // Strided — collect row-by-row directly into bytes
        let bpp = core::mem::size_of::<P>();
        let mut bytes = alloc::vec::Vec::with_capacity(w * h * bpp);
        for row in img.rows() {
            bytes.extend_from_slice(row.as_bytes());
        }
        (bytes, w as u32, h as u32)
    }
}
