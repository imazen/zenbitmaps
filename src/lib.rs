//! # zenbitmaps
//!
//! PNM/PAM/PFM, BMP, farbfeld, QOI, TGA, Radiance HDR, and Windows ICO image format
//! decoder and encoder.
//!
//! Reference bitmap formats for codec testing and apples-to-apples comparisons.
//! Pure safe-Rust (`no_std` with `alloc`), panic-free.
//!
//! ## Architecture
//!
//! Each enabled format exposes a canonical `<Fmt>EncoderConfig` / `<Fmt>DecoderConfig`
//! pair (implementing `zencodec` 0.2 traits when the `zencodec` feature is enabled)
//! together with a lightweight typed free-function pair (`encode_<fmt>` / `decode_<fmt>`)
//! over the same options, validation, limits, and cancellation. Direct `encode_<fmt>`
//! and streaming `RowEncoder` (PNM, farbfeld, QOI, HDR) preserve the caller's declared
//! pixel layout; one-shot `zencodec` `Encoder::encode` (and full-frame buffered BMP/TGA
//! `RowEncoder` at finish) may additionally apply lossless dead-lane compaction
//! (dropping provably all-opaque alpha or chroma-free RGB when no explicit container
//! variant pins the layout).
//!
//! Where a format has a canonical packed byte layout (for example 8-bit sRGB RGB/RGBA
//! or native-endian 16-bit/f32 samples), `<Fmt>EncoderConfig` (and `<Fmt>Encoder` with
//! `zencodec`) provides explicit named byte-slice encode methods such as
//! `encode_rgb8_srgb`, `encode_rgba8_srgb`, `encode_gray8_srgb`, `encode_rgba16_ne_srgb`,
//! and `encode_rgbf32_ne_linear` that validate dimensions, overflow, exact byte length,
//! and alignment before running the same encoding policy.
//!
//! Format-specific container or raw-code operations live in their format modules:
//! `pnm`, `bmp`, `dib`, `tga`, and `ico`.
//!
//! ## Quick Start
//!
//! Enable the `pnm` feature for this example.
//!
//! ```
//! # #[cfg(feature = "pnm")]
//! # {
//! use zenbitmaps::{PnmDecoderConfig, PnmEncoderConfig, Unstoppable, decode_pnm, encode_pnm};
//! use zenpixels::{PixelFormat, PixelView};
//!
//! let samples = [255u8, 0, 0, 0, 255, 0];
//! let view = PixelView::from_bytes(&samples, 2, 1, PixelFormat::RGB8_SRGB)?;
//! let encoded = encode_pnm(view, &PnmEncoderConfig::new(), Unstoppable)?;
//! let decoded = decode_pnm(&encoded, &PnmDecoderConfig::new(), Unstoppable)?;
//! assert_eq!(decoded.as_view().row(0), &samples);
//!
//! // Canonical packed byte-slice option over the same config and policy:
//! let encoded_bytes = PnmEncoderConfig::new().encode_rgb8_srgb(&samples, 2, 1, Unstoppable)?;
//! assert_eq!(encoded_bytes, encoded);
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
//!     Some(ImageFormat::Ico) => { /* Windows icon */ }
//!     None => { /* unknown format */ }
//!     _ => { /* future formats */ }
//! }
//! ```
//!
//! ## Zero-Copy Decoding
//!
//! For binary PNM/PAM files with `MAXVAL=255` (the common case), `decode_pnm`
//! and [`decode`] return `PixelCow::Borrowed` pointing directly into the input
//! slice with no allocation or copy. Formats requiring transformation (BMP row
//! flip, farbfeld endian swap, QOI/TGA/HDR/ICO) return owned `PixelBuf` rasters.
//!
//! ## Cooperative Cancellation & Resource Limits
//!
//! Every function takes a `stop` parameter implementing [`enough::Stop`]. Pass
//! [`Unstoppable`] when cancellation is not needed. Configure [`Limits`] via
//! `with_limits` on any config or pass them to [`decode_with_limits`]:
//!
//! ```
//! # #[cfg(feature = "pnm")]
//! # {
//! # use zenbitmaps::*;
//! let limits = Limits {
//!     max_width: Some(4096),
//!     max_height: Some(4096),
//!     max_pixels: Some(16_000_000),
//!     max_memory_bytes: Some(64 * 1024 * 1024),
//! };
//! let data = PnmEncoderConfig::new().encode_rgb8_srgb(&[0u8; 3], 1, 1, Unstoppable)?;
//! let decoded = decode_with_limits(&data, &limits, Unstoppable)?;
//! assert_eq!(decoded.width(), 1);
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

/// Netpbm (PBM/PGM/PPM/PAM) raw sample-code and multi-frame sequence operations.
#[cfg(feature = "pnm")]
pub mod pnm;

#[cfg(feature = "farbfeld")]
mod farbfeld;

#[cfg(feature = "hdr")]
mod hdr;

/// TGA 2.0 inspection, authored metadata, and indexed TGA operations.
#[cfg(feature = "tga")]
pub mod tga;

#[cfg(feature = "qoi")]
mod qoi;

/// BMP metadata probing, native BGR decoding, color resolution, indexed/bitfields/OS/2 writers, and BMP arrays.
#[cfg(feature = "bmp")]
pub mod bmp;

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
        feature = "ico",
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
        feature = "ico",
    ),
))]
mod inventory;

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

// ── Per-format configs & format option types (unconditional per format) ──

#[cfg(feature = "pnm")]
pub use pnm::{
    PamInfo, PfmByteOrder, PfmOptions, PfmScaleConvention, PnmAlphaPolicy, PnmDecoderConfig,
    PnmEncoderConfig, PnmGrayPolicy, PnmIntegerOptions, PnmSamplePolicy, PnmTransfer, PnmVariant,
};

#[cfg(feature = "farbfeld")]
pub use farbfeld::{FarbfeldDecoderConfig, FarbfeldEncoderConfig};

#[cfg(feature = "bmp")]
pub use bmp::{
    BmpArray, BmpArrayEntry, BmpCalibration, BmpColorReference, BmpDecoderConfig, BmpEncoderConfig,
    BmpGrayEncoding, BmpIndexEncoding, BmpMetadata, BmpPermissiveness, BmpRasterOptions,
};

#[cfg(feature = "qoi")]
pub use qoi::{QoiDecoderConfig, QoiEncoderConfig};

#[cfg(feature = "tga")]
pub use tga::{
    TgaCompression, TgaDecoderConfig, TgaDeveloperDirectory, TgaEncoderConfig, TgaExtension,
    TgaInterleave, TgaMetadata, TgaOrigin, TgaWriteOptions,
};

#[cfg(feature = "hdr")]
pub use hdr::{
    HdrCompression, HdrDecoderConfig, HdrEncoderConfig, HdrReadOptions, HdrSamplePolicy,
    HdrWriteOptions,
};

#[cfg(feature = "ico")]
pub use ico::{IcoDecoderConfig, IcoEncoderConfig, IcoEntryFormat, IcoEntrySelection};

// ── zencodec jobs, encoders, decoders, and collection adapters ───────────

#[cfg(all(feature = "zencodec", feature = "pnm"))]
pub use codec::{PnmDecodeJob, PnmDecoder, PnmEncodeJob, PnmEncoder, PnmRowEncoder};

#[cfg(all(feature = "zencodec", feature = "bmp"))]
pub use codec::{BmpDecodeJob, BmpDecoder, BmpEncodeJob, BmpEncoder, BmpRowEncoder};

#[cfg(all(feature = "zencodec", feature = "farbfeld"))]
pub use codec::{
    FarbfeldDecodeJob, FarbfeldDecoder, FarbfeldEncodeJob, FarbfeldEncoder, FarbfeldRowEncoder,
};

#[cfg(all(feature = "zencodec", feature = "qoi"))]
pub use codec::{
    QoiDecodeJob, QoiDecoder, QoiEncodeJob, QoiEncoder, QoiIncrementalDecoder, QoiRowEncoder,
};

#[cfg(all(feature = "zencodec", feature = "hdr"))]
pub use codec::{HdrDecodeJob, HdrDecoder, HdrEncodeJob, HdrEncoder, HdrRowEncoder};

#[cfg(all(feature = "zencodec", feature = "tga"))]
pub use codec::{TgaDecodeJob, TgaDecoder, TgaEncodeJob, TgaEncoder, TgaRowEncoder};

#[cfg(all(feature = "zencodec", feature = "ico"))]
pub use codec::{
    IcoCollectionConfig, IcoDecodeJob, IcoDecoder, IcoEncodeJob, IcoEncoder, IcoRowEncoder,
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
/// Radiance HDR (`#?RADIANCE`/`#?RGBE`), PNM (`P1`–`P7`/`Pf`/`PF`), ICO
/// (`00 00 01 00` with nonzero count), and TGA (header heuristic + v2 footer,
/// checked last since TGA has no magic bytes).
///
/// ```
/// use zenbitmaps::*;
///
/// assert_eq!(detect_format(b"P6 ..."), Some(ImageFormat::Pnm));
/// assert_eq!(detect_format(b"BM..."), Some(ImageFormat::Bmp));
/// assert_eq!(detect_format(b"farbfeld..."), Some(ImageFormat::Farbfeld));
/// assert_eq!(detect_format(&[0, 0, 1, 0, 1, 0]), Some(ImageFormat::Ico));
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
    // Windows ICO: reserved=0, type=1, count>=1.
    // Checked before TGA because TGA color_map_type=0 forbids image_type=1.
    if data.len() >= 6 && data[..4] == [0, 0, 1, 0] && u16::from_le_bytes([data[4], data[5]]) > 0 {
        return Some(ImageFormat::Ico);
    }

    // TGA: no reliable magic bytes, so this MUST be last.
    // TGA v2 footer ("TRUEVISION-XFILE.\0" at EOF-26) is checked first
    // as a definitive signal when the full file is available.
    if data.len() >= 18 {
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
        let reserved_ok = descriptor & 0xC0 == 0;
        let id_length_ok = data[0] < 128;

        if reserved_ok
            && id_length_ok
            && matches!(image_type, 1 | 2 | 3 | 9 | 10 | 11)
            && color_map_type <= 1
            && width > 0
            && height > 0
        {
            let depth_ok = match image_type {
                1 | 9 => matches!(pixel_depth, 8 | 16) && color_map_type == 1,
                2 | 10 => matches!(pixel_depth, 15 | 16 | 24 | 32),
                3 | 11 => pixel_depth == 8 || (pixel_depth, alpha_bits) == (16, 8),
                _ => false,
            };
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

// ── Auto-detect decode ───────────────────────────────────────────────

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

fn decode_raster_auto<'a>(
    data: &'a [u8],
    limits: Option<&Limits>,
    stop: &dyn Stop,
) -> Result<zenpixels::PixelCow<'a>> {
    #[cfg(not(any(
        feature = "pnm",
        feature = "farbfeld",
        feature = "bmp",
        feature = "hdr",
        feature = "qoi",
        feature = "tga",
        feature = "ico",
    )))]
    let _ = (limits, stop);

    match detect_format(data) {
        Some(ImageFormat::Bmp) => {
            #[cfg(any(feature = "dib-png", feature = "dib-jpeg"))]
            {
                embedded::stop_check(stop)?;
                if let Some(pixels) = dib::decode_embedded_bmp(data, limits, stop)? {
                    return Ok(zenpixels::PixelCow::Owned(pixels));
                }
            }
            #[cfg(feature = "bmp")]
            return bmp::decode(data, limits, stop)?.into_pixel_cow();
            #[cfg(not(feature = "bmp"))]
            Err(at!(BitmapError::UnsupportedVariant(
                UnsupportedKind::Type,
                "BMP support requires the 'bmp' feature".into(),
            )))
        }
        Some(ImageFormat::Ico) => {
            #[cfg(feature = "ico")]
            {
                let mut config = IcoDecoderConfig::new();
                if let Some(lim) = limits {
                    config = config.with_limits(lim.clone());
                }
                ico::decode_with_config(data, &config, stop).map(zenpixels::PixelCow::Owned)
            }
            #[cfg(not(feature = "ico"))]
            Err(at!(BitmapError::UnsupportedVariant(
                UnsupportedKind::Type,
                "ICO support requires the 'ico' feature".into(),
            )))
        }
        Some(ImageFormat::Farbfeld) => {
            #[cfg(feature = "farbfeld")]
            return farbfeld::decode(data, limits, stop)?.into_pixel_cow();
            #[cfg(not(feature = "farbfeld"))]
            Err(at!(BitmapError::UnsupportedVariant(
                UnsupportedKind::Type,
                "Farbfeld support requires the 'farbfeld' feature".into(),
            )))
        }
        Some(ImageFormat::Qoi) => {
            #[cfg(feature = "qoi")]
            return qoi::decode(data, limits, stop)?.into_pixel_cow();
            #[cfg(not(feature = "qoi"))]
            Err(at!(BitmapError::UnsupportedVariant(
                UnsupportedKind::Type,
                "QOI support requires the 'qoi' feature".into(),
            )))
        }
        Some(ImageFormat::Pnm) => {
            #[cfg(feature = "pnm")]
            return pnm::decode(data, limits, stop)?.into_pixel_cow();
            #[cfg(not(feature = "pnm"))]
            Err(at!(BitmapError::UnsupportedVariant(
                UnsupportedKind::Type,
                "PNM support requires the 'pnm' feature".into(),
            )))
        }
        Some(ImageFormat::Hdr) => {
            #[cfg(feature = "hdr")]
            return hdr::decode(data, limits, stop)?.into_pixel_cow();
            #[cfg(not(feature = "hdr"))]
            Err(at!(BitmapError::UnsupportedVariant(
                UnsupportedKind::Type,
                "HDR support requires the 'hdr' feature".into(),
            )))
        }
        Some(ImageFormat::Tga) => {
            #[cfg(feature = "tga")]
            return tga::decode_with_extension(
                data,
                limits,
                alloc_util::AllocPref::CodecDefault,
                stop,
            )?
            .into_pixel_cow();
            #[cfg(not(feature = "tga"))]
            Err(at!(BitmapError::UnsupportedVariant(
                UnsupportedKind::Type,
                "TGA support requires the 'tga' feature".into(),
            )))
        }
        None => Err(at!(BitmapError::UnrecognizedFormat)),
    }
}

// ── Lightweight typed encode/decode pair per format ──────────────────

/// Encode a zenpixels view as PNM/PAM/PFM using [`PnmEncoderConfig`].
#[cfg(feature = "pnm")]
pub fn encode_pnm(
    pixels: zenpixels::PixelView<'_>,
    config: &PnmEncoderConfig,
    stop: impl Stop,
) -> Result<alloc::vec::Vec<u8>> {
    pnm::encode_with_config(pixels, config, &stop)
}

/// Decode PNM/PAM/PFM using [`PnmDecoderConfig`], borrowing pixels zero-copy
/// for binary P5/P6/P7 images with `MAXVAL=255`.
#[cfg(feature = "pnm")]
pub fn decode_pnm<'a>(
    data: &'a [u8],
    config: &PnmDecoderConfig,
    stop: impl Stop,
) -> Result<zenpixels::PixelCow<'a>> {
    pnm::decode_with_config(data, config, &stop)
}

/// Encode a zenpixels view as farbfeld using [`FarbfeldEncoderConfig`].
#[cfg(feature = "farbfeld")]
pub fn encode_farbfeld(
    pixels: zenpixels::PixelView<'_>,
    config: &FarbfeldEncoderConfig,
    stop: impl Stop,
) -> Result<alloc::vec::Vec<u8>> {
    farbfeld::encode_with_config(pixels, config, &stop)
}

/// Decode farbfeld to native-endian sRGB RGBA16 pixels using [`FarbfeldDecoderConfig`].
#[cfg(feature = "farbfeld")]
pub fn decode_farbfeld(
    data: &[u8],
    config: &FarbfeldDecoderConfig,
    stop: impl Stop,
) -> Result<zenpixels::PixelBuf> {
    farbfeld::decode_with_config(data, config, &stop)
}

/// Encode a zenpixels view as BMP using [`BmpEncoderConfig`].
#[cfg(feature = "bmp")]
pub fn encode_bmp(
    pixels: zenpixels::PixelView<'_>,
    config: &BmpEncoderConfig,
    stop: impl Stop,
) -> Result<alloc::vec::Vec<u8>> {
    bmp::encode_with_config(pixels, config, &stop)
}

/// Decode BMP (including embedded `BI_PNG`/`BI_JPEG` when enabled) using [`BmpDecoderConfig`].
#[cfg(feature = "bmp")]
pub fn decode_bmp(
    data: &[u8],
    config: &BmpDecoderConfig,
    stop: impl Stop,
) -> Result<zenpixels::PixelBuf> {
    bmp::decode_with_config(data, config, &stop)
}

/// Encode a zenpixels view as QOI using [`QoiEncoderConfig`].
#[cfg(feature = "qoi")]
pub fn encode_qoi(
    pixels: zenpixels::PixelView<'_>,
    config: &QoiEncoderConfig,
    stop: impl Stop,
) -> Result<alloc::vec::Vec<u8>> {
    qoi::encode_with_config(pixels, config, &stop)
}

/// Decode QOI using [`QoiDecoderConfig`] (strict end-marker validation by default).
#[cfg(feature = "qoi")]
pub fn decode_qoi(
    data: &[u8],
    config: &QoiDecoderConfig,
    stop: impl Stop,
) -> Result<zenpixels::PixelBuf> {
    qoi::decode_with_config(data, config, &stop)
}

/// Encode a zenpixels view as TGA using [`TgaEncoderConfig`].
#[cfg(feature = "tga")]
pub fn encode_tga(
    pixels: zenpixels::PixelView<'_>,
    config: &TgaEncoderConfig,
    stop: impl Stop,
) -> Result<alloc::vec::Vec<u8>> {
    tga::encode_with_config(pixels, config, &stop)
}

/// Decode TGA using [`TgaDecoderConfig`] (honoring TGA 2.0 extension color and alpha by default).
#[cfg(feature = "tga")]
pub fn decode_tga(
    data: &[u8],
    config: &TgaDecoderConfig,
    stop: impl Stop,
) -> Result<zenpixels::PixelBuf> {
    tga::decode_with_config(data, config, &stop)
}

/// Encode a zenpixels view as Radiance HDR using [`HdrEncoderConfig`].
#[cfg(feature = "hdr")]
pub fn encode_hdr(
    pixels: zenpixels::PixelView<'_>,
    config: &HdrEncoderConfig,
    stop: impl Stop,
) -> Result<alloc::vec::Vec<u8>> {
    hdr::encode_with_config(pixels, config, &stop)
}

/// Decode Radiance HDR using [`HdrDecoderConfig`].
#[cfg(feature = "hdr")]
pub fn decode_hdr(
    data: &[u8],
    config: &HdrDecoderConfig,
    stop: impl Stop,
) -> Result<zenpixels::PixelBuf> {
    hdr::decode_with_config(data, config, &stop)
}

/// Encode a single-entry Windows ICO (1..=256 pixels) using [`IcoEncoderConfig`].
#[cfg(feature = "ico")]
pub fn encode_ico(
    pixels: zenpixels::PixelView<'_>,
    config: &IcoEncoderConfig,
    stop: impl Stop,
) -> Result<alloc::vec::Vec<u8>> {
    ico::encode_with_config(pixels, config, &stop)
}

/// Decode one selected entry from a Windows ICO using [`IcoDecoderConfig`].
#[cfg(feature = "ico")]
pub fn decode_ico(
    data: &[u8],
    config: &IcoDecoderConfig,
    stop: impl Stop,
) -> Result<zenpixels::PixelBuf> {
    ico::decode_with_config(data, config, &stop)
}

#[cfg(any(
    feature = "pnm",
    feature = "farbfeld",
    feature = "bmp",
    feature = "qoi",
    feature = "tga",
    feature = "hdr",
    feature = "ico",
))]
pub(crate) fn require_display_order(pixels: &zenpixels::PixelView<'_>) -> Result<()> {
    if pixels.orientation() != zenpixels::Orientation::Identity {
        return Err(at!(BitmapError::Unrepresentable(
            "apply the pending orientation before encoding"
        )));
    }
    Ok(())
}
