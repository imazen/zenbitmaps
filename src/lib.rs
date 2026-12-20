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
//! `decode` returns a zenpixels `PixelCow`. Call `as_view()` to borrow its
//! pixels or `into_owned()` to retain them beyond the input file's lifetime.
//!
//! The raster writers take a `PixelView` with the sample layout and color
//! interpretation together. Lossy sample precision changes require an explicit
//! `PnmSamplePolicy` or `HdrSamplePolicy` where the format supports them.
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
//! # use zenpixels::PixelView;
//! # let view = PixelView::from_bytes(&[0u8; 3], 1, 1, zenpixels::formats::RGB8_SRGB.clone()).unwrap();
//! # let data = encode_pnm_variant(view, PnmVariant::BinaryPpm, Unstoppable).unwrap();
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

use decode::DecodeOutput;
pub use enough::{Stop, Unstoppable};
pub use error::{BitmapError, Result, UnsupportedKind};
pub use limits::Limits;
pub use pixel::ImageFormat;
#[cfg(any(
    feature = "pnm",
    all(feature = "farbfeld", feature = "zencodec"),
    feature = "bmp",
    feature = "qoi",
    feature = "tga",
    feature = "hdr",
))]
use pixel::PixelLayout;
/// Re-export of [`whereat::At`] so callers can name the public error type
/// `At<BitmapError>` without depending on `whereat` directly.
pub use whereat::At;

#[cfg(feature = "bmp")]
pub use bmp::{BmpMetadata, BmpPermissiveness};

#[cfg(feature = "bmp")]
pub use bmp::array::{BmpArray, BmpArrayEntry, encode_bmp_array};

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

/// Decode an enabled bitmap format, borrowing pixels where the file stores
/// native samples directly. The returned format carries the decoded color.
pub fn decode(data: &[u8], stop: impl Stop) -> Result<zenpixels::PixelCow<'_>> {
    decode_raster_auto(data, None, &stop)
}

/// Decode an enabled bitmap format with resource limits.
pub fn decode_with_limits<'a>(
    data: &'a [u8],
    limits: &Limits,
    stop: impl Stop,
) -> Result<zenpixels::PixelCow<'a>> {
    decode_raster_auto(data, Some(limits), &stop)
}

fn decode_raster_auto<'a>(
    data: &'a [u8],
    limits: Option<&Limits>,
    stop: &dyn Stop,
) -> Result<zenpixels::PixelCow<'a>> {
    #[cfg(any(feature = "dib-png", feature = "dib-jpeg"))]
    if data.starts_with(b"BM") {
        embedded::stop_check(stop)?;
        if let Some(pixels) = dib::decode_embedded_bmp(data, limits, stop)? {
            return Ok(zenpixels::PixelCow::Owned(pixels));
        }
    }
    decode_dispatch(data, limits, stop)?.into_pixel_cow()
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
            return tga::decode_with_extension(
                data,
                limits,
                alloc_util::AllocPref::CodecDefault,
                stop,
            );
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
    require_display_order(&pixels)?;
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
pub use pnm::variants::{
    PnmAlphaPolicy, PnmGrayPolicy, PnmIntegerOptions, PnmSamplePolicy, PnmTransfer, PnmVariant,
};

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
    require_display_order(&pixels)?;
    pnm::variants::encode(pixels, variant, options, &stop)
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
    require_display_order(&pixels)?;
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
    require_display_order(&codes)?;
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
    require_display_order(&pixels)?;
    pnm::variants::encode(pixels, variant, PnmIntegerOptions::new(), &stop)
}

// ── Farbfeld encode/decode ────────────────────────────────────────────

/// Decode farbfeld to native-endian sRGB RGBA16 pixels.
#[cfg(feature = "farbfeld")]
pub fn decode_farbfeld_raster(
    data: &[u8],
    limits: Option<&Limits>,
    stop: impl Stop,
) -> Result<zenpixels::PixelBuf> {
    farbfeld::decode(data, limits, &stop)?
        .into_pixel_buf()
        .map_err(decode::buffer_error)
}

/// Write farbfeld from a zenpixels view. Eight-bit samples widen exactly to U16.
#[cfg(feature = "farbfeld")]
pub fn encode_farbfeld_view(
    pixels: zenpixels::PixelView<'_>,
    stop: impl Stop,
) -> Result<alloc::vec::Vec<u8>> {
    require_display_order(&pixels)?;
    farbfeld::encode_view(pixels, &stop)
}

/// Decode farbfeld data to pixels.
///
/// Also auto-detected by [`decode()`] via the `"farbfeld"` magic bytes.
/// Output layout is always `SampleLayout::RGBA16`.
#[cfg(feature = "farbfeld")]
pub fn decode_farbfeld(data: &[u8], stop: impl Stop) -> Result<zenpixels::PixelBuf> {
    decode_farbfeld_raster(data, None, stop)
}

/// Decode farbfeld with resource limits.
#[cfg(feature = "farbfeld")]
pub fn decode_farbfeld_with_limits(
    data: &[u8],
    limits: &Limits,
    stop: impl Stop,
) -> Result<zenpixels::PixelBuf> {
    decode_farbfeld_raster(data, Some(limits), stop)
}

// ── TGA encode/decode ────────────────────────────────────────────────

/// Decode TGA data to pixels.
///
/// Also auto-detected by [`decode()`] via header heuristics (TGA has no magic bytes).
/// Output is RGB8, RGBA8, Gray8, or GrayAlpha8.
#[cfg(feature = "tga")]
pub fn decode_tga(data: &[u8], stop: impl Stop) -> Result<zenpixels::PixelBuf> {
    decode_tga_raster(data, None, stop)
}

/// Decode TGA with resource limits.
#[cfg(feature = "tga")]
pub fn decode_tga_with_limits(
    data: &[u8],
    limits: &Limits,
    stop: impl Stop,
) -> Result<zenpixels::PixelBuf> {
    decode_tga_raster(data, Some(limits), stop)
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
    require_display_order(&pixels)?;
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
    require_display_order(&indices)?;
    require_display_order(&palette)?;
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
    require_display_order(&pixels)?;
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

// ── HDR encode/decode ────────────────────────────────────────────────

/// Decode Radiance HDR data to pixels.
///
/// Also auto-detected by [`decode()`] via `#?RADIANCE` / `#?RGBE` magic.
/// Output layout is always `SampleLayout::RGBF32`.
#[cfg(feature = "hdr")]
pub fn decode_hdr(data: &[u8], stop: impl Stop) -> Result<zenpixels::PixelBuf> {
    hdr::decode(data, None, &stop)?
        .into_pixel_buf()
        .map_err(decode::buffer_error)
}

/// Decode Radiance HDR with resource limits.
#[cfg(feature = "hdr")]
pub fn decode_hdr_with_limits(
    data: &[u8],
    limits: &Limits,
    stop: impl Stop,
) -> Result<zenpixels::PixelBuf> {
    hdr::decode(data, Some(limits), &stop)?
        .into_pixel_buf()
        .map_err(decode::buffer_error)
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

#[cfg(feature = "hdr")]
pub use hdr::encode::{HdrCompression, HdrSamplePolicy, HdrWriteOptions};

/// Write an explicitly configured Radiance image from a zenpixels view.
#[cfg(feature = "hdr")]
pub fn encode_hdr_view(
    pixels: zenpixels::PixelView<'_>,
    options: HdrWriteOptions<'_>,
    stop: impl Stop,
) -> Result<alloc::vec::Vec<u8>> {
    require_display_order(&pixels)?;
    hdr::encode::encode_view(pixels, options, &stop)
}

// ── QOI encode/decode ────────────────────────────────────────────────

/// Decode a complete QOI file, preserving the transfer flag and alpha.
#[cfg(feature = "qoi")]
pub fn decode_qoi_raster(
    data: &[u8],
    limits: Option<&Limits>,
    stop: impl Stop,
) -> Result<zenpixels::PixelBuf> {
    let (pixels, _) = qoi::decode_with_header_and_alloc_pref(
        data,
        limits,
        alloc_util::AllocPref::CodecDefault,
        true,
        &stop,
    )?;
    pixels.into_pixel_buf().map_err(decode::buffer_error)
}

/// Decode QOI data to pixels.
///
/// Also auto-detected by [`decode()`] via the `"qoif"` magic bytes.
/// Output layout is `SampleLayout::RGB8` or `SampleLayout::RGBA8`.
#[cfg(feature = "qoi")]
pub fn decode_qoi(data: &[u8], stop: impl Stop) -> Result<zenpixels::PixelBuf> {
    qoi::decode(data, None, &stop)?
        .into_pixel_buf()
        .map_err(decode::buffer_error)
}

/// Decode QOI with resource limits.
#[cfg(feature = "qoi")]
pub fn decode_qoi_with_limits(
    data: &[u8],
    limits: &Limits,
    stop: impl Stop,
) -> Result<zenpixels::PixelBuf> {
    qoi::decode(data, Some(limits), &stop)?
        .into_pixel_buf()
        .map_err(decode::buffer_error)
}

/// Decode a complete QOI file, requiring a valid end marker and exact pixel count.
#[cfg(feature = "qoi")]
pub fn decode_qoi_strict(
    data: &[u8],
    limits: Option<&Limits>,
    stop: impl Stop,
) -> Result<zenpixels::PixelBuf> {
    decode_qoi_raster(data, limits, stop)
}

/// Encode a zenpixels view as QOI with its sRGB or linear-sRGB transfer flag.
/// Supports RGB/BGR and straight-alpha RGBA/BGRA with 8-bit samples.
#[cfg(feature = "qoi")]
pub fn encode_qoi_view(
    view: zenpixels::PixelView<'_>,
    stop: impl Stop,
) -> Result<alloc::vec::Vec<u8>> {
    require_display_order(&view)?;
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
        (SampleType::U8, ChannelOrder::Bgrx, _)
            if format == &zenpixels::PixelFormat::BGRX8_SRGB =>
        {
            PixelLayout::Bgrx8
        }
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
    require_display_order(&pixels)?;
    bmp::encode::encode_color_reference(pixels, reference, &stop)
}

#[cfg(feature = "bmp")]
pub use bmp::variants::{BmpGrayEncoding, BmpIndexEncoding, BmpRasterOptions};

/// Encode a zenpixels RGB, RGBA or grayscale view with BMP raster options.
#[cfg(feature = "bmp")]
pub fn encode_bmp_view(
    pixels: zenpixels::PixelView<'_>,
    options: BmpRasterOptions,
    stop: impl Stop,
) -> Result<alloc::vec::Vec<u8>> {
    require_display_order(&pixels)?;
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
    require_display_order(&indices)?;
    require_display_order(&palette)?;
    bmp::variants::encode_indexed(indices, palette, encoding, options, &stop)
}

/// Encode sRGB RGB or straight RGBA in a U16 or U32 bitfield pixel layout.
#[cfg(feature = "bmp")]
pub fn encode_bmp_bitfields(
    pixels: zenpixels::PixelView<'_>,
    options: BmpRasterOptions,
    stop: impl Stop,
) -> Result<alloc::vec::Vec<u8>> {
    require_display_order(&pixels)?;
    bmp::variants::encode_bitfields(pixels, options, &stop)
}

/// Encode an OS/2 2.x BMP with 24-bit run-length compression.
#[cfg(feature = "bmp")]
pub fn encode_bmp_os2_rle24(
    pixels: zenpixels::PixelView<'_>,
    stop: impl Stop,
) -> Result<alloc::vec::Vec<u8>> {
    require_display_order(&pixels)?;
    bmp::rle24::encode(pixels, &stop)
}

/// Encode a black-and-white Gray8 sRGB view using OS/2 Huffman compression.
#[cfg(feature = "bmp")]
pub fn encode_bmp_os2_huffman(
    pixels: zenpixels::PixelView<'_>,
    stop: impl Stop,
) -> Result<alloc::vec::Vec<u8>> {
    require_display_order(&pixels)?;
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
pub fn decode_bmp(data: &[u8], stop: impl Stop) -> Result<zenpixels::PixelBuf> {
    decode_bmp_raster(data, None, stop)
}

/// Decode BMP with resource limits.
#[cfg(feature = "bmp")]
pub fn decode_bmp_with_limits(
    data: &[u8],
    limits: &Limits,
    stop: impl Stop,
) -> Result<zenpixels::PixelBuf> {
    decode_bmp_raster(data, Some(limits), stop)
}

/// Decode BMP data in native byte order (BGR for 24-bit, BGRA for 32-bit).
///
/// Unlike [`decode_bmp`], this skips the BGR→RGB channel swizzle,
/// returning pixels in the BMP-native byte order. The output layout will be
/// `SampleLayout::BGR8`, `SampleLayout::BGRA8`, or `SampleLayout::GRAY8`.
#[cfg(feature = "bmp")]
pub fn decode_bmp_native(data: &[u8], stop: impl Stop) -> Result<zenpixels::PixelBuf> {
    bmp::decode_native(data, None, &stop)?
        .into_pixel_buf()
        .map_err(decode::buffer_error)
}

/// Decode BMP in native byte order with resource limits.
#[cfg(feature = "bmp")]
pub fn decode_bmp_native_with_limits(
    data: &[u8],
    limits: &Limits,
    stop: impl Stop,
) -> Result<zenpixels::PixelBuf> {
    bmp::decode_native(data, Some(limits), &stop)?
        .into_pixel_buf()
        .map_err(decode::buffer_error)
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
) -> Result<zenpixels::PixelBuf> {
    bmp::decode_with_permissiveness(data, None, permissiveness, &stop)?
        .into_pixel_buf()
        .map_err(decode::buffer_error)
}

/// Decode BMP with a specific permissiveness level and resource limits.
#[cfg(feature = "bmp")]
pub fn decode_bmp_permissive_with_limits(
    data: &[u8],
    permissiveness: BmpPermissiveness,
    limits: &Limits,
    stop: impl Stop,
) -> Result<zenpixels::PixelBuf> {
    bmp::decode_with_permissiveness(data, Some(limits), permissiveness, &stop)?
        .into_pixel_buf()
        .map_err(decode::buffer_error)
}

#[cfg(any(
    feature = "pnm",
    feature = "farbfeld",
    feature = "bmp",
    feature = "qoi",
    feature = "tga",
    feature = "hdr",
))]
pub(crate) fn require_display_order(pixels: &zenpixels::PixelView<'_>) -> Result<()> {
    if pixels.orientation() != zenpixels::Orientation::Identity {
        return Err(at!(BitmapError::Unrepresentable(
            "apply the pending orientation before encoding"
        )));
    }
    Ok(())
}

/// Decode into a caller-provided view with the same dimensions and pixel format.
///
/// The destination may be strided. Cancellation and format checks take place
/// before copying any pixels into it.
pub fn decode_into(
    data: &[u8],
    mut destination: zenpixels::PixelViewMut<'_>,
    stop: impl Stop,
) -> Result<()> {
    let decoded = decode_raster_auto(data, None, &stop)?;
    if decoded.format() != destination.format()
        || decoded.as_view().orientation() != destination.orientation()
    {
        return Err(at!(BitmapError::Unrepresentable(
            "decoded pixel format does not match the destination view"
        )));
    }
    stop.check()
        .map_err(|reason| at!(BitmapError::from(reason)))?;
    destination
        .copy_from(decoded.as_view())
        .map_err(decode::buffer_error)
}
