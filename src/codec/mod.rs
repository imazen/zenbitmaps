//! zencodec trait implementations for zenbitmaps.
//!
//! Provides per-format codec pairs:
//! - PNM: PnmEncoderConfig / PnmDecoderConfig (requires `pnm` feature)
//! - BMP: BmpEncoderConfig / BmpDecoderConfig (requires `bmp` feature)
//! - Farbfeld: FarbfeldEncoderConfig / FarbfeldDecoderConfig (requires `farbfeld` feature)

use alloc::borrow::Cow;
use alloc::string::ToString as _;
use alloc::vec::Vec;
use enough::Stop;
use zencodec::decode::{DecodeCapabilities, DecodeOutput, OutputInfo};
use zencodec::encode::{EncodeCapabilities, EncodeOutput};
use zencodec::{ImageFormat, ImageInfo, Metadata, ResourceLimits};
#[cfg(any(
    feature = "pnm",
    feature = "farbfeld",
    feature = "bmp",
    feature = "qoi",
    feature = "ico"
))]
use zenpixels::ChannelOrder;
#[cfg(all(test, feature = "rgb", feature = "imgref"))]
use zenpixels::ColorSpace;
#[cfg(any(
    feature = "convert",
    feature = "pnm",
    feature = "farbfeld",
    feature = "bmp",
    feature = "qoi",
    feature = "tga"
))]
use zenpixels::PixelBuf;
#[cfg(any(
    feature = "pnm",
    feature = "farbfeld",
    feature = "bmp",
    feature = "qoi",
    feature = "tga"
))]
use zenpixels::SampleType;
use zenpixels::{PixelFormat, PixelView};

use crate::error::BitmapError;
use crate::limits::Limits;

/// Source encoding details shared by all lossless bitmap formats.
///
/// Lossless bitmap formats have no meaningful quality metric.
#[cfg(any(
    feature = "pnm",
    feature = "farbfeld",
    feature = "bmp",
    feature = "qoi",
    feature = "tga",
    feature = "ico"
))]
#[derive(Debug, Clone, Copy)]
pub struct BitmapSourceEncoding;

#[cfg(any(
    feature = "pnm",
    feature = "farbfeld",
    feature = "bmp",
    feature = "qoi",
    feature = "tga",
    feature = "ico"
))]
impl zencodec::decode::SourceEncodingDetails for BitmapSourceEncoding {
    fn source_generic_quality(&self) -> Option<f32> {
        None
    }

    fn is_lossless(&self) -> bool {
        true
    }
}

/// Shared `estimate_encode_resources` body for the trivial bitmap encoders.
///
/// PNM/BMP/farbfeld/HDR/TGA/QOI all encode in a single serial pass with no
/// meaningful working set — peak heap is essentially the input buffer plus the
/// output buffer, and wall time tracks pixel count linearly. `out_ratio` scales
/// the output estimate per format (raw/uncompressed formats are ~1.0× the input;
/// RLE/QOI-style coders compress some content, so they get a lower fraction).
///
/// These numbers are **structural, not calibrated** — they exist so the unified
/// `zencodec::estimate` API has a sane per-codec answer, not a measured fit. The
/// `pixels / 400_000` time term is a coarse "MP-per-few-ms" placeholder; revisit
/// with a real sweep if a consumer ever needs accuracy here.
pub(crate) fn trivial_encode_resources(
    image: &zencodec::estimate::ImageCharacteristics,
    compute: &zencodec::estimate::ComputeEnvironment,
    out_ratio: f64,
) -> zencodec::estimate::ResourceEstimate {
    use zencodec::estimate::{ResourceEstimate, ThreadingInformation};

    let input = image.uncompressed_frame_bytes();
    let out = (input as f64 * out_ratio) as u64;
    // Peak ≈ input held while the output buffer is built; typical = input + out.
    let typ = input.saturating_add(out);
    let time_ms = (image.pixels() as f64 / 400_000.0) as u64;

    ResourceEstimate::new(typ, time_ms)
        .with_peak_memory_bytes_max(typ.saturating_add(input))
        .with_threading(ThreadingInformation::SERIAL)
        .at_cores(compute.cores())
}

/// Cold bitmap row sinks retain extra runtime pages beyond the live-allocation
/// model.
#[cfg(any(
    feature = "pnm",
    feature = "farbfeld",
    feature = "bmp",
    feature = "qoi",
    feature = "tga",
    feature = "hdr"
))]
pub(crate) const BITMAP_ENCODE_RUNTIME_ALLOWANCE: u64 = 1024 * 1024;

#[cfg(any(
    feature = "pnm",
    feature = "farbfeld",
    feature = "bmp",
    feature = "qoi",
    feature = "tga",
    feature = "hdr"
))]
fn frame_buffer_floor(image: &zencodec::estimate::ImageCharacteristics) -> u64 {
    image
        .pixels()
        .saturating_mul(image.pixel_format().layout().bytes_per_pixel().max(4) as u64)
}

#[cfg(any(
    feature = "pnm",
    feature = "farbfeld",
    feature = "bmp",
    feature = "qoi",
    feature = "tga",
    feature = "hdr"
))]
fn admission_peak(
    estimate: &zencodec::estimate::ResourceEstimate,
    image: &zencodec::estimate::ImageCharacteristics,
) -> u64 {
    let estimated = estimate.peak_memory_bytes_est().unwrap_or(0);
    let maximum = estimate.peak_memory_bytes_max().unwrap_or(0);
    estimated.max(maximum).max(frame_buffer_floor(image))
}

/// Shared `estimate_encode_resources` body with per-format conservative
/// `peak_memory_bytes_max` bounds covering input, conversion/codec staging,
/// output growth, and cold row-sink runtime pages.
#[cfg(any(
    feature = "pnm",
    feature = "farbfeld",
    feature = "bmp",
    feature = "qoi",
    feature = "tga",
    feature = "hdr"
))]
pub(crate) fn bitmap_encode_resources(
    image: &zencodec::estimate::ImageCharacteristics,
    compute: &zencodec::estimate::ComputeEnvironment,
    out_ratio: f64,
    file_bytes: u64,
    staging_bytes: u64,
) -> zencodec::estimate::ResourceEstimate {
    let base = trivial_encode_resources(image, compute, out_ratio);
    // The pipeline can retain its packed input, a conversion, and a codec
    // staging buffer together. Output can be kept by both the row encoder
    // and its consumer, with an old allocation live when a Vec grows.
    let bound = image
        .uncompressed_frame_bytes()
        .saturating_add(staging_bytes.saturating_mul(2))
        .saturating_add(file_bytes.saturating_mul(6))
        .max(admission_peak(&base, image))
        .saturating_add(BITMAP_ENCODE_RUNTIME_ALLOWANCE);
    base.with_peak_memory_bytes_max(bound)
}

/// Shared `estimate_decode_resources` body with per-format conservative
/// `peak_memory_bytes_max` bounds covering the output frame, retained native
/// rasters during layout negotiation, and per-format scratch buffers.
#[cfg(any(
    feature = "pnm",
    feature = "farbfeld",
    feature = "bmp",
    feature = "qoi",
    feature = "tga",
    feature = "hdr"
))]
pub(crate) fn bitmap_decode_resources(
    image: &zencodec::estimate::ImageCharacteristics,
    compute: &zencodec::estimate::ComputeEnvironment,
    native_pixel_bytes: u64,
    scratch_bytes: u64,
) -> zencodec::estimate::ResourceEstimate {
    let base = trivial_decode_resources(image, compute);
    // The native decoder can retain its raster while copying into a PixelBuf
    // and negotiating a different output layout. The base model accounts for
    // the output frame; add both native rasters and variable scratch.
    let bound = admission_peak(&base, image)
        .saturating_add(image.pixels().saturating_mul(native_pixel_bytes * 2))
        .saturating_add(scratch_bytes);
    base.with_peak_memory_bytes_max(bound)
}

/// Shared `estimate_decode_resources` body for the trivial bitmap decoders.
///
/// PNM/BMP/farbfeld/HDR/TGA/QOI decode in a single serial pass whose working
/// set is **essentially the output pixel buffer only** — there is no entropy
/// coder, no multi-pass transform, no tile assembly. Peak heap is the decoded
/// buffer plus a small fixed overhead (one scanline of scratch, the ≤256-entry
/// BMP palette, the encoded input still mapped). [`ImageCharacteristics`]
/// reports the *decoded* pixel format, so `image.uncompressed_frame_bytes()`
/// is exactly that output buffer (`pixels × bytes_per_pixel`).
///
/// Like [`trivial_encode_resources`] these numbers are **structural, not
/// calibrated**; the `pixels / 400_000` time term is a coarse placeholder.
///
/// [`ImageCharacteristics`]: zencodec::estimate::ImageCharacteristics
pub(crate) fn trivial_decode_resources(
    image: &zencodec::estimate::ImageCharacteristics,
    compute: &zencodec::estimate::ComputeEnvironment,
) -> zencodec::estimate::ResourceEstimate {
    use zencodec::estimate::{ResourceEstimate, ThreadingInformation};

    // Fixed scratch overhead: one wide scanline + palette + small bookkeeping.
    // 64 KiB comfortably covers the bounded per-row / palette buffers these
    // formats allocate alongside the output.
    const FIXED_OVERHEAD: u64 = 64 * 1024;

    let output = image.uncompressed_frame_bytes();
    let typ = output.saturating_add(FIXED_OVERHEAD);
    let time_ms = (image.pixels() as f64 / 400_000.0) as u64;

    ResourceEstimate::new(typ, time_ms)
        .with_peak_memory_bytes_max(typ.saturating_add(FIXED_OVERHEAD))
        .with_threading(ThreadingInformation::SERIAL)
        .at_cores(compute.cores())
}

// ══════════════════════════════════════════════════════════════════════
// Per-format codec modules
// ══════════════════════════════════════════════════════════════════════

mod decode_selection;
use decode_selection::negotiate_bitmap_output;
#[cfg(any(
    feature = "pnm",
    feature = "farbfeld",
    feature = "bmp",
    feature = "qoi",
    feature = "hdr"
))]
mod operating_point;
#[cfg(any(feature = "pnm", feature = "farbfeld", feature = "hdr"))]
mod row_stream;
#[cfg_attr(
    not(any(
        feature = "pnm",
        feature = "farbfeld",
        feature = "bmp",
        feature = "tga",
        feature = "hdr",
        feature = "ico"
    )),
    allow(dead_code)
)]
mod strips;

#[cfg(feature = "pnm")]
mod pnm_codec;
#[cfg(feature = "pnm")]
pub use pnm_codec::*;

#[cfg(feature = "bmp")]
mod bmp_codec;
#[cfg(feature = "bmp")]
pub use bmp_codec::*;

#[cfg(feature = "farbfeld")]
mod farbfeld_codec;
#[cfg(feature = "farbfeld")]
pub use farbfeld_codec::*;

#[cfg(feature = "qoi")]
mod qoi_codec;
#[cfg(feature = "qoi")]
pub use qoi_codec::*;

#[cfg(feature = "hdr")]
mod hdr_codec;
#[cfg(feature = "hdr")]
pub use hdr_codec::*;

#[cfg(feature = "ico")]
mod ico_codec;
#[cfg(feature = "ico")]
pub use ico_codec::*;

#[cfg(feature = "tga")]
mod tga_codec;

/// Reduce a pixel view to its load-bearing form before format mapping.
///
/// Raw formats pay the FULL price for dead lanes — an unused alpha
/// channel is +33 % of every row, chroma-free RGB is 3× gray, and
/// bit-replicated U16 doubles U8 — with no entropy coder downstream to
/// absorb it. `try_reduce_to_load_bearing_format` is bit-exact
/// invertible narrowing (zenpixels-convert #30): live alpha, real
/// chroma, or genuine high bits all suppress the reduction, so this can
/// never lose information — `None` means "encode the original view".
///
/// Codec-aware: the reduction can narrow chroma-free RGB(A) down to
/// grayscale, but QOI and BMP have no grayscale encode path, so a blind
/// reduction would turn an encodable all-gray RGB buffer into an
/// `UnsupportedVariant` error. `can_encode` is the codec's own
/// encode-format predicate — the reduced buffer is used only if the codec
/// can actually encode it; otherwise `None` is returned and the caller
/// encodes the original (broader) view. Narrowing only ever loses
/// encodability via the →Gray path, so codecs that support grayscale can
/// pass `|_| true` safely.
#[cfg(all(
    feature = "convert",
    any(feature = "pnm", feature = "bmp", feature = "tga", feature = "qoi")
))]
pub(crate) fn reduce_for_raw_encode(
    pixels: &PixelView<'_>,
    can_encode: impl Fn(&PixelFormat) -> bool,
) -> Option<PixelBuf> {
    let reduced = zenpixels_convert::compact_to_buf(pixels).ok()??;
    if can_encode(reduced.format()) {
        Some(reduced)
    } else {
        None
    }
}

/// Compacted or losslessly converted single-slab pixel buffer whose
/// `Arc<ColorOrigin>` and `Arc<HdrMetadata>` heap wrappers have been unwrapped
/// onto the stack via [`PixelBuf::try_into_parts`], leaving only `parts.storage`
/// on the heap.
pub(crate) struct CompactedPixels {
    parts: zenpixels::PixelBufParts,
    claims: zenpixels::SampleClaims,
}

#[allow(dead_code)]
impl CompactedPixels {
    /// Exact live heap capacity held by this buffer.
    pub(crate) fn held_bytes(&self) -> usize {
        self.parts.storage.byte_capacity()
    }

    /// Borrow as a [`PixelView`] with zero heap allocation.
    pub(crate) fn as_view(&self) -> PixelView<'_> {
        let slice = &self.parts.storage.as_bytes()[self.parts.byte_offset..];
        PixelView::new(
            slice,
            self.parts.width,
            self.parts.height,
            self.parts.stride_bytes,
            &self.parts.format,
        )
        .expect("PixelBufParts geometry is already validated")
        .with_origin(&self.parts.origin)
        .with_hdr_ref(&self.parts.hdr)
        .with_orientation(self.parts.orientation)
        .with_assumed_claims(self.claims)
    }
}

/// Attempt optional lossless dead-lane compaction only when the `convert`
/// feature is enabled and the active `max_memory_bytes` cap (if any) leaves
/// enough headroom for the temporary compacted buffer plus its encoded output
/// (`min_output_bytes`).
///
/// Unwraps `PixelBuf` into [`CompactedPixels`] immediately so the converter's
/// `Arc<ColorOrigin>` and `Arc<HdrMetadata>` heap allocations are freed before
/// any encoded output buffer is allocated. When `convert` is disabled or
/// `max_memory_bytes` is tight, returns `None` and encodes the original view.
#[cfg(any(feature = "pnm", feature = "bmp", feature = "qoi", feature = "tga"))]
pub(crate) fn reduce_for_raw_encode_bounded(
    pixels: &PixelView<'_>,
    limits: Option<&Limits>,
    min_output_bytes: usize,
    can_encode: impl Fn(&PixelFormat) -> bool,
) -> Option<CompactedPixels> {
    #[cfg(not(feature = "convert"))]
    {
        let _ = (pixels, limits, min_output_bytes, can_encode);
        None
    }
    #[cfg(feature = "convert")]
    {
        if let Some(max) = limits.and_then(|l| l.max_memory_bytes) {
            let frame = (pixels.width() as u64)
                .saturating_mul(pixels.height() as u64)
                .saturating_mul(pixels.format().layout().bytes_per_pixel() as u64);
            // Reserve headroom for alignment rounding (up to 63 B) plus the
            // temporary `Arc<ColorOrigin>` / `Arc<HdrMetadata>` allocated by
            // `compact_to_buf` before `try_into_parts` frees them.
            let needed = frame
                .saturating_add(min_output_bytes as u64)
                .saturating_add(256);
            if needed > max {
                return None;
            }
        }
        let buf = reduce_for_raw_encode(pixels, can_encode)?;
        let claims = buf.attached_claims();
        let parts = buf.try_into_parts().ok()?;
        Some(CompactedPixels { parts, claims })
    }
}

/// When the `convert` feature is enabled and `pixels.format()` is not already
/// accepted by `supported`, attempt a strictly lossless conversion to the first
/// compatible format in `supported` (respecting `limits.max_memory_bytes` and
/// cooperative cancellation).
///
/// Returns `Ok(None)` when `convert` is disabled, when `pixels.format()` is
/// already natively supported, or when no lossless conversion exists (so the
/// caller falls through to [`unsupported_encode_format`] with opt-in guidance).
#[allow(dead_code)]
pub(crate) fn convert_for_encode_bounded(
    pixels: &PixelView<'_>,
    supported: &[PixelFormat],
    limits: Option<&Limits>,
    min_output_bytes: usize,
    stop: &dyn Stop,
) -> Result<Option<CompactedPixels>, whereat::At<zencodec::CodecError>> {
    #[cfg(not(feature = "convert"))]
    {
        let _ = (pixels, supported, limits, min_output_bytes, stop);
        Ok(None)
    }
    #[cfg(feature = "convert")]
    {
        use zenpixels_convert::{AlphaPolicy, ConvertPolicy, RowPlan};

        if !pixels.format().packing().is_full()
            || is_encode_format_supported(pixels.format(), supported)
        {
            return Ok(None);
        }
        let policy = ConvertPolicy::lossless().with_alpha(AlphaPolicy::DiscardIfOpaque);
        let plan = supported
            .iter()
            .find_map(|target| RowPlan::build(pixels.format(), target.clone(), &policy, None).ok());
        let Some(plan) = plan else {
            return Ok(None);
        };
        let width = pixels.width();
        let height = pixels.height();
        let dst_fmt = plan.destination_format();
        let dst_bpp = dst_fmt.layout().bytes_per_pixel();
        let dst_bytes = (width as usize)
            .checked_mul(height as usize)
            .and_then(|n| n.checked_mul(dst_bpp))
            .ok_or(BitmapError::DimensionsTooLarge { width, height })?;
        if let Some(lim) = limits {
            lim.check(width, height).map_err(zencodec::CodecError::of)?;
            crate::limits::check_encode_memory(
                dst_bytes.saturating_add(min_output_bytes),
                Some(lim),
            )
            .map_err(zencodec::CodecError::of)?;
        }
        stop.check().map_err(BitmapError::from)?;
        let mut target = PixelBuf::new(width, height, dst_fmt.clone())
            .map_err(buffer_err_to_bitmap)
            .map_err(zencodec::CodecError::of)?;
        let src_bpp = pixels.format().layout().bytes_per_pixel();
        const PIXELS_PER_BATCH: usize = 4096;
        {
            let mut dst_view = target.as_view_mut();
            for y in 0..height {
                let src_row = pixels.row(y);
                let dst_row = dst_view.row_mut(y);
                for x in (0..width as usize).step_by(PIXELS_PER_BATCH) {
                    stop.check().map_err(BitmapError::from)?;
                    let count = (width as usize - x).min(PIXELS_PER_BATCH) as u32;
                    plan.convert_row(&src_row[x * src_bpp..], &mut dst_row[x * dst_bpp..], count)
                        .map_err(|e| {
                            BitmapError::InvalidData(alloc::string::ToString::to_string(&e))
                        })?;
                }
            }
        }
        target.assume_claims(plan.output_claims());
        let claims = target.attached_claims();
        let parts = target.try_into_parts().map_err(|_| {
            BitmapError::InvalidData("converted encode raster was not single-slab".into())
        })?;
        Ok(Some(CompactedPixels { parts, claims }))
    }
}
#[cfg(feature = "tga")]
pub use tga_codec::*;

// ══════════════════════════════════════════════════════════════════════
// Shared helpers
// ══════════════════════════════════════════════════════════════════════

#[cfg(feature = "qoi")]
pub(crate) fn contiguous_bytes<'a>(
    pixels: &PixelView<'a>,
) -> Result<Cow<'a, [u8]>, whereat::At<zencodec::CodecError>> {
    pixels.to_contiguous_bytes().map_err(|e| match e.error() {
        zenpixels::BufferError::AllocationFailed => BitmapError::OutOfMemory(e.to_string()).into(),
        _ => BitmapError::InvalidData(e.to_string()).into(),
    })
}

/// Deduct `held` live heap bytes from the effective `max_memory_bytes` budget
/// stored in `(limits, config_limits)` so a buffered row encoder's nested
/// whole-image encode cannot exceed the caller's peak memory limit while the
/// retained frame buffer is still alive.
#[cfg(any(
    feature = "pnm",
    feature = "bmp",
    feature = "tga",
    feature = "hdr",
    feature = "ico"
))]
pub(crate) fn deduct_encode_memory(
    mut limits: Option<ResourceLimits>,
    mut config_limits: Option<Limits>,
    held: usize,
) -> Result<(Option<ResourceLimits>, Option<Limits>), whereat::At<zencodec::CodecError>> {
    if let Some(lim) = limits.as_mut() {
        if let Some(max) = lim.max_memory_bytes {
            let Some(rem) = max.checked_sub(held as u64) else {
                return Err(whereat::At::<zencodec::CodecError>::from(
                    BitmapError::LimitExceeded(alloc::format!(
                        "retained encode buffer {held} bytes exceeds memory limit {max}"
                    )),
                ));
            };
            lim.max_memory_bytes = Some(rem);
        }
    } else if let Some(lim) = config_limits.as_mut()
        && let Some(max) = lim.max_memory_bytes
    {
        let Some(rem) = max.checked_sub(held as u64) else {
            return Err(whereat::At::<zencodec::CodecError>::from(
                BitmapError::LimitExceeded(alloc::format!(
                    "retained encode buffer {held} bytes exceeds memory limit {max}"
                )),
            ));
        };
        lim.max_memory_bytes = Some(rem);
    }
    Ok((limits, config_limits))
}

/// The job's `max_output_bytes` against `total`: the whole file, bytes already
/// handed out included.
pub(crate) fn check_output_total(
    limits: Option<&ResourceLimits>,
    total: u64,
) -> Result<(), whereat::At<zencodec::CodecError>> {
    match limits {
        Some(l) => l
            .check_output_size(total)
            .map_err(|e| crate::error::BitmapError::LimitExceeded(alloc::format!("{e}")).into()),
        None => Ok(()),
    }
}

pub(crate) fn convert_limits(limits: &ResourceLimits) -> Limits {
    Limits {
        max_width: limits.max_width.map(u64::from),
        max_height: limits.max_height.map(u64::from),
        max_pixels: limits.max_pixels,
        max_memory_bytes: limits.max_memory_bytes,
    }
}

pub(crate) fn limits_to_resource_limits(limits: &Limits) -> ResourceLimits {
    let mut rl = ResourceLimits::none();
    rl.max_width = limits.max_width.map(|w| w.min(u64::from(u32::MAX)) as u32);
    rl.max_height = limits.max_height.map(|h| h.min(u64::from(u32::MAX)) as u32);
    rl.max_pixels = limits.max_pixels;
    rl.max_memory_bytes = limits.max_memory_bytes;
    rl
}

#[cfg(feature = "pnm")]
pub(crate) fn header_to_image_info(header: &crate::pnm::PnmHeader) -> ImageInfo {
    use crate::PixelLayout;
    let has_alpha = header
        .layout
        .default_format()
        .layout()
        .order()
        .has_alpha_slot();
    let bit_depth: u8 = match header.layout {
        PixelLayout::GrayF32 | PixelLayout::RgbF32 => 32,
        _ if header.maxval > 255 => 16,
        _ => 8,
    };
    // PFM is linear. For integer PNM, keep the common sRGB convention.
    let cicp = match header.layout {
        PixelLayout::GrayF32 | PixelLayout::RgbF32 => {
            zencodec::Cicp::new(1, 8, 0, true) // BT.709 primaries, Linear transfer
        }
        _ => zencodec::Cicp::SRGB,
    };
    ImageInfo::new(header.width, header.height, ImageFormat::Pnm)
        .with_alpha(has_alpha)
        .with_bit_depth(bit_depth)
        .with_channel_count(header.depth as u8)
        .with_cicp(cicp)
        .with_source_encoding_details(BitmapSourceEncoding)
}

#[cfg(feature = "tga")]
pub(crate) fn layout_to_pixel_format(layout: crate::PixelLayout) -> PixelFormat {
    use crate::PixelLayout;
    match layout {
        PixelLayout::Bgr8 | PixelLayout::Bgrx8 => PixelFormat::RGB8_SRGB,
        _ => layout.default_format(),
    }
}

#[cfg(feature = "tga")]
pub(crate) fn decoded_pixel_format(layout: crate::PixelLayout, has_alpha: bool) -> PixelFormat {
    let format = layout_to_pixel_format(layout);
    if !has_alpha && format.layout().order().has_alpha_slot() {
        format
            .with_alpha(zenpixels::AlphaMode::Opaque)
            .expect("layout has an alpha slot")
    } else {
        format
    }
}

fn buffer_err_to_bitmap(e: whereat::At<zenpixels::BufferError>) -> whereat::At<BitmapError> {
    match e.error() {
        zenpixels::BufferError::AllocationFailed => {
            whereat::at!(BitmapError::OutOfMemory(e.to_string()))
        }
        _ => whereat::at!(BitmapError::InvalidData(e.to_string())),
    }
}

#[cfg(any(
    feature = "pnm",
    feature = "farbfeld",
    feature = "bmp",
    feature = "qoi",
    feature = "tga"
))]
fn layout_to_pixel_buffer(decoded: crate::decode::DecodeOutput<'_>) -> crate::Result<PixelBuf> {
    use crate::PixelLayout;

    let (width, height, layout) = (decoded.width, decoded.height, decoded.layout);
    if !matches!(layout, PixelLayout::Bgr8 | PixelLayout::Bgrx8) {
        return decoded.into_pixel_buf().map_err(buffer_err_to_bitmap);
    }
    let color = decoded.pixel_format().color().clone();
    let pixels = match layout {
        PixelLayout::Bgr8 => {
            let mut pixels = decoded.into_pixel_bytes();
            for pixel in pixels.as_chunks_mut::<3>().0 {
                pixel.swap(0, 2);
            }
            pixels
        }
        PixelLayout::Bgrx8 => decoded
            .pixels()
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|&[b, g, r, _]| [r, g, b])
            .collect(),
        _ => unreachable!("native layouts returned above"),
    };
    let color = color.with_alpha(zenpixels::AlphaMode::None);
    let format = PixelFormat::new(zenpixels::SampleLayout::RGB8, color)
        .map_err(|error| whereat::at!(BitmapError::InvalidData(error.to_string())))?;
    PixelBuf::from_bytes(pixels, width, height, format).map_err(buffer_err_to_bitmap)
}

/// Run an inventory walk the way the decode path treats the input under this job's settings.
///
/// A pulse that has stopped fails the call, as it would fail `decode()`. When the job's
/// input-size, dimension or output-size limits make the decoder reject the file before it
/// reads pixels, every consumed top-level part says so in its detail. `output` is the
/// declared `(width, height, output bytes per pixel)`, with `None` bytes per pixel where the
/// decode path skips the output-size check.
#[cfg(feature = "inventory")]
pub(crate) fn job_inventory(
    data: &[u8],
    pulse: &dyn zencodec::Pulse,
    max_input_bytes: Option<u64>,
    limits: Option<&Limits>,
    output: impl FnOnce() -> Option<(u32, u32, Option<usize>)>,
    walk: impl FnOnce(
        &[u8],
        &crate::inventory::WalkControl<'_>,
    )
        -> Result<zencodec::inventory::Inventory, zencodec::inventory::InventoryError>,
) -> Result<zencodec::inventory::Inventory, whereat::At<zencodec::CodecError>> {
    let stopped = || -> Result<(), whereat::At<zencodec::CodecError>> {
        if let Err(r) = pulse.check() {
            return Err(BitmapError::from(r).into());
        }
        Ok(())
    };
    stopped()?;
    if let Some(max) = max_input_bytes
        && data.len() as u64 > max
    {
        use zencodec::errors::CategorizedError;
        let cause = zencodec::LimitExceeded::InputSize {
            actual: data.len() as u64,
            max,
        };
        return Err(zencodec::CodecError::from_parts(
            Some("zenbitmaps"),
            cause.category(),
            alloc::boxed::Box::new(cause),
        )
        .into());
    }
    let control = crate::inventory::WalkControl::new(pulse);
    let result = walk(data, &control);
    control.check();
    if let Some(reason) = control.reason() {
        return Err(BitmapError::from(reason).into());
    }
    let mut inv = match result {
        Ok(inv) => inv,
        Err(e) => {
            use zencodec::errors::CategorizedError;
            return Err(zencodec::CodecError::from_parts(
                Some("zenbitmaps"),
                e.category(),
                alloc::boxed::Box::new(e),
            )
            .into());
        }
    };
    let mut why: Option<alloc::string::String> = None;
    if let Some((w, h, bpp)) = output() {
        if let Err(e) = crate::limits::check_dimensions(w, h, limits) {
            why = Some(e.error().to_string());
        } else if let Some(bpp) = bpp {
            let icc_bytes = inv
                .parts()
                .iter()
                .filter(|p| {
                    p.disposition()
                        == zencodec::inventory::Disposition::Metadata(
                            zencodec::inventory::MetadataKind::Icc,
                        )
                })
                .try_fold(0usize, |sum, p| {
                    sum.checked_add(usize::try_from(p.range().end - p.range().start).ok()?)
                });
            let out = (w as usize)
                .checked_mul(h as usize)
                .and_then(|px| px.checked_mul(bpp))
                .and_then(|pixels| pixels.checked_add(icc_bytes?));
            match out {
                None => why = Some("output size overflows usize".into()),
                Some(out) => {
                    if let Err(e) = crate::limits::check_output_size(out, limits) {
                        why = Some(e.error().to_string());
                    }
                }
            }
        }
    }
    if let Some(why) = why {
        for id in inv.children(None) {
            let Some(p) = inv.get(id) else { continue };
            if !p.disposition().is_consumed() {
                continue;
            }
            let d = match &p.detail() {
                Some(d) => alloc::format!(
                    "{d}; the decoder rejects this file under the job's limits: {why}"
                ),
                None => {
                    alloc::format!("the decoder rejects this file under the job's limits: {why}")
                }
            };
            inv.set_detail(id, d);
        }
    }
    stopped()?;
    Ok(inv)
}

#[cfg(any(feature = "bmp", feature = "qoi"))]
pub(crate) fn decode_output_with_info_and_descriptor(
    decoded: crate::decode::DecodeOutput<'_>,
    info: ImageInfo,
    descriptor: PixelFormat,
) -> crate::Result<DecodeOutput> {
    let pixels = layout_to_pixel_buffer(decoded)?
        .relabel_format(descriptor)
        .map_err(buffer_err_to_bitmap)?;
    Ok(DecodeOutput::new(pixels, info).with_source_encoding_details(BitmapSourceEncoding))
}

#[cfg(any(feature = "pnm", feature = "farbfeld", feature = "tga"))]
pub(crate) fn decode_output_from_internal(
    decoded: crate::decode::DecodeOutput<'_>,
    info: ImageInfo,
) -> crate::Result<DecodeOutput> {
    let format = info.format;
    let mut pixels = layout_to_pixel_buffer(decoded)?;
    // Evidence describes the normalized current samples, not the source maxval.
    // PFM is floating point and has no canonical integer-grid statement.
    if format == ImageFormat::Pnm
        && matches!(
            pixels.format().layout().sample(),
            SampleType::U8 | SampleType::U16
        )
    {
        let exact = zenpixels::sample::ExactDepth::measure(&pixels.as_view())
            .map_err(|e| whereat::at!(BitmapError::InvalidData(e.to_string())))?;
        let mut claims = pixels.attached_claims();
        claims.depth = Some(exact);
        pixels.assume_claims(claims);
    }
    Ok(DecodeOutput::new(pixels, info).with_source_encoding_details(BitmapSourceEncoding))
}

/// Convert a [`zencodec::decode::SinkError`] into this crate's codec error type.
pub(crate) fn wrap_sink_error(
    err: zencodec::decode::SinkError,
) -> whereat::At<zencodec::CodecError> {
    BitmapError::InvalidData(err.to_string()).into()
}

#[cfg(any(
    feature = "convert",
    feature = "pnm",
    feature = "farbfeld",
    feature = "bmp",
    feature = "qoi",
    feature = "tga",
    feature = "ico"
))]
pub(crate) fn is_encode_format_supported(format: &PixelFormat, supported: &[PixelFormat]) -> bool {
    let supported_opaque = format.alpha() == zenpixels::AlphaMode::Opaque
        && format
            .clone()
            .with_alpha(zenpixels::AlphaMode::Straight)
            .is_ok_and(|straight| supported.contains(&straight));
    supported.contains(format) || supported_opaque
}

#[derive(Debug)]
struct PixelFormatUnsupportedError {
    inner: BitmapError,
    message: alloc::string::String,
}

impl core::fmt::Display for PixelFormatUnsupportedError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(&self.message)
    }
}

impl core::error::Error for PixelFormatUnsupportedError {
    fn source(&self) -> Option<&(dyn core::error::Error + 'static)> {
        Some(&self.inner)
    }
}

impl zencodec::errors::CategorizedError for PixelFormatUnsupportedError {
    fn codec_name(&self) -> Option<&'static str> {
        Some("zenbitmaps")
    }

    fn category(&self) -> zencodec::ErrorCategory {
        self.inner.category()
    }
}

/// Build an `UnsupportedOperation::PixelFormat` error with an actionable
/// message listing the accepted native formats and explaining how to opt in to
/// automatic lossless conversion (`convert` feature) or explicit lossy
/// conversion (`zenpixels-convert` with `ConvertPolicy::permissive()`).
#[cold]
#[inline(never)]
#[track_caller]
pub(crate) fn unsupported_encode_format(
    got: &PixelFormat,
    supported: &[PixelFormat],
) -> whereat::At<zencodec::CodecError> {
    use core::fmt::Write as _;
    use whereat::ErrorAtExt as _;

    let mut list = alloc::string::String::new();
    for (i, fmt) in supported.iter().enumerate() {
        if i > 0 {
            list.push_str(", ");
        }
        let _ = write!(list, "{fmt:?}");
    }
    #[cfg(not(feature = "convert"))]
    let message = alloc::format!(
        "unsupported pixel format {got:?}; accepted native formats: [{list}]. \
         Enable the `convert` feature on `zenbitmaps` for automatic lossless conversion, \
         or convert explicitly with `zenpixels-convert` \
         (`ConvertPolicy::permissive()` to opt in to lossy conversions)."
    );
    #[cfg(feature = "convert")]
    let message = alloc::format!(
        "cannot losslessly represent {got:?}; accepted native formats: [{list}]. \
         Convert explicitly with `zenpixels-convert` \
         (e.g. `view.convert_to(&target, &ConvertPolicy::permissive())`) \
         to opt in to lossy conversions."
    );
    zencodec::CodecError::of(
        PixelFormatUnsupportedError {
            inner: BitmapError::from(zencodec::UnsupportedOperation::PixelFormat),
            message,
        }
        .start_at(),
    )
}

/// Require a stored layout and color interpretation the file writer can carry.
#[cfg(any(
    feature = "pnm",
    feature = "farbfeld",
    feature = "bmp",
    feature = "qoi",
    feature = "tga",
    feature = "ico"
))]
fn validate_encode_format(
    format: &PixelFormat,
    supported: &[PixelFormat],
) -> Result<(), whereat::At<zencodec::CodecError>> {
    if is_encode_format_supported(format, supported) {
        Ok(())
    } else {
        Err(unsupported_encode_format(format, supported))
    }
}

/// Populate `ImageInfo`'s source color metadata accurately from a decoded
/// `zenpixels::ColorSpace` without falsely stamping sRGB onto non-sRGB CICP,
/// custom-gamma, or custom-chromaticity inputs.
#[cfg(any(feature = "bmp", feature = "ico"))]
pub(crate) fn apply_color_space_to_image_info(
    mut info: ImageInfo,
    color: &zenpixels::ColorSpace,
) -> ImageInfo {
    match color {
        zenpixels::ColorSpace::Icc { profile, .. } => {
            info = info
                .with_icc_profile(profile.clone())
                .with_color_authority(zencodec::color::ColorAuthority::Icc);
        }
        zenpixels::ColorSpace::Untagged { .. } => {}
        zenpixels::ColorSpace::Gray {
            transfer,
            range,
            diffuse_white: None,
            ..
        } => {
            if let Some(tc) = transfer.to_cicp() {
                info = info
                    .with_cicp(zencodec::Cicp::new(
                        1,
                        tc,
                        0,
                        *range == zenpixels::SignalRange::Full,
                    ))
                    .with_color_authority(zencodec::color::ColorAuthority::Cicp);
            }
        }
        other => {
            if let Ok(cicp) = other.project_cicp() {
                info = info
                    .with_cicp(cicp)
                    .with_color_authority(zencodec::color::ColorAuthority::Cicp);
            }
        }
    }
    info
}

/// A logically opaque view may still contain arbitrary stored alpha. The
/// raw writers accept it only when the stored lane already encodes opacity.
#[cfg(any(
    feature = "pnm",
    feature = "farbfeld",
    feature = "bmp",
    feature = "qoi",
    feature = "tga",
    feature = "hdr",
    feature = "ico"
))]
fn validate_encode_opacity(
    pixels: &PixelView<'_>,
    stop: &dyn Stop,
) -> Result<(), whereat::At<zencodec::CodecError>> {
    crate::pixel::validate_opaque_alpha(pixels, stop).map_err(|err| match err.error() {
        BitmapError::Unrepresentable(_)
            if pixels.orientation() == zenpixels::Orientation::Identity =>
        {
            BitmapError::from(zencodec::UnsupportedOperation::PixelFormat).into()
        }
        _ => zencodec::CodecError::of(err),
    })
}

fn check_row_encoder(failed: bool) -> Result<(), whereat::At<zencodec::CodecError>> {
    if failed {
        return Err(
            BitmapError::InvalidData("row encoder failed on an earlier operation".into()).into(),
        );
    }
    Ok(())
}

/// Shared declaration validation for `EncodeJob::plan_encode` and `EncodeJob::row_encoder`.
pub(crate) fn validate_encode_declaration(
    decl: &zencodec::encode::EncodeDeclaration,
    limits: Option<&Limits>,
    pulse: &zencodec::SharedPulse,
) -> Result<(), whereat::At<zencodec::CodecError>> {
    pulse
        .check()
        .map_err(|r| whereat::At::<zencodec::CodecError>::from(BitmapError::from(r)))?;
    if decl.width == 0 || decl.height == 0 {
        return Err(BitmapError::InvalidData("dimensions must be non-zero".into()).into());
    }
    decl.validate_format().map_err(|e| {
        whereat::At::<zencodec::CodecError>::from(BitmapError::InvalidData(e.to_string()))
    })?;
    decl.validate_exact_depth().map_err(|e| {
        whereat::At::<zencodec::CodecError>::from(BitmapError::InvalidData(e.to_string()))
    })?;
    if let Some(lim) = limits {
        lim.check(decl.width, decl.height)
            .map_err(zencodec::CodecError::of)?;
    }
    Ok(())
}

/// Admit the checked color policy independently of unrelated encode settings.
///
/// Admits [`EncodePolicy::none`](zencodec::encode::EncodePolicy::none) and any
/// [`ColorEmitPolicy`](zencodec::ColorEmitPolicy), rejecting `strict` and any
/// future `#[non_exhaustive]` field atomically.
pub(crate) fn admit_color_encode_policy(
    policy: zencodec::encode::EncodePolicy,
) -> Result<Option<zencodec::encode::EncodePolicy>, zencodec::UnsupportedOperation> {
    use zencodec::encode::EncodePolicy;
    if policy == EncodePolicy::none() {
        return Ok(None);
    }
    let mut admitted = EncodePolicy::none();
    admitted.color = policy.color;
    // Reject `strict` or any field added by a future zencodec version atomically.
    if admitted != policy {
        return Err(zencodec::UnsupportedOperation::EncodePolicy);
    }
    Ok(Some(policy))
}

/// Validate output color representability under a checked `EncodePolicy` for
/// carrier-free sRGB bitmap encoders.
///
/// Unchecked encodes (`policy == None`) are left untouched; checked encodes
/// delegate to [`zencodec::color::resolve_color_emit`] so non-sRGB pixel
/// formats fail loudly before output.
#[cfg(any(feature = "bmp", feature = "farbfeld", feature = "ico"))]
pub(crate) fn validate_carrier_free_encode_color(
    format: &PixelFormat,
    policy: Option<zencodec::encode::EncodePolicy>,
    caps: &EncodeCapabilities,
) -> Result<(), whereat::At<zencodec::CodecError>> {
    let Some(policy) = policy else {
        return Ok(());
    };
    let color_policy = policy.resolve_color(zencodec::ColorEmitPolicy::Balanced);
    let channels = match format.layout().order() {
        ChannelOrder::Gray | ChannelOrder::GrayAlpha => 1,
        _ => 3,
    };
    let source = zencodec::SourceColor::default().with_channel_count(channels);
    zencodec::color::resolve_color_emit(&source, format.color(), caps, color_policy)
        .map(|_| ())
        .map_err(|_| {
            whereat::At::<zencodec::CodecError>::from(BitmapError::from(
                zencodec::UnsupportedOperation::PixelFormat,
            ))
        })
}

/// Checked metadata-retention admission for carrier-free sRGB bitmap encoders.
#[cfg(any(
    feature = "bmp",
    feature = "qoi",
    feature = "farbfeld",
    feature = "tga",
    feature = "ico"
))]
pub(crate) fn admit_carrier_free_metadata_policy(
    meta: Metadata,
    policy: zencodec::MetadataPolicy,
) -> Result<(), zencodec::encode::BoxedError> {
    admit_carrier_free_metadata_policy_with_cicp(meta, policy, &[zencodec::Cicp::SRGB])
}

/// Checked metadata-retention admission for carrier-free bitmap encoders with
/// explicit natively-signaled CICP values.
///
/// Admits empty metadata under any policy and non-empty records whose every
/// populated field is discarded by `policy`. Refuses any retained field (or any
/// unrecognised future `#[non_exhaustive]` field) with
/// [`UnsupportedOperation::MetadataRetention`](zencodec::UnsupportedOperation::MetadataRetention).
pub(crate) fn admit_carrier_free_metadata_policy_with_cicp(
    meta: Metadata,
    policy: zencodec::MetadataPolicy,
    native_cicp: &[zencodec::Cicp],
) -> Result<(), zencodec::encode::BoxedError> {
    use zencodec::Orientation;
    let refuse = || {
        let err: whereat::At<zencodec::CodecError> =
            BitmapError::from(zencodec::UnsupportedOperation::MetadataRetention).into();
        alloc::boxed::Box::new(err) as zencodec::encode::BoxedError
    };
    if meta == Metadata::none() {
        return Ok(());
    }
    // Guard against future #[non_exhaustive] fields on Metadata: clearing every
    // known field must yield Metadata::none(), otherwise refuse conservatively.
    let mut residual = meta.clone();
    residual.icc_profile = None;
    residual.exif = None;
    residual.xmp = None;
    residual.cicp = None;
    residual.content_light_level = None;
    residual.mastering_display = None;
    residual.diffuse_white = None;
    residual.orientation = Orientation::Identity;
    if residual != Metadata::none() {
        return Err(refuse());
    }

    let fields = policy.fields();
    let keeps_icc = retains_icc(meta.icc_profile.as_deref(), policy);
    let keeps_orientation =
        fields.exif.orientation.keeps() && meta.orientation != Orientation::Identity;
    let keeps_cicp = fields.cicp.keeps() && meta.cicp.is_some_and(|c| !native_cicp.contains(&c));
    let keeps_hdr = fields.hdr.keeps()
        && (meta.content_light_level.is_some()
            || meta.mastering_display.is_some()
            || meta.diffuse_white.is_some());
    let keeps_xmp = fields.xmp.keeps() && meta.xmp.is_some();
    // Without an EXIF parser, any EXIF payload under a policy that does not
    // discard all EXIF categories cannot be proven empty after filtering.
    let keeps_exif = meta.exif.is_some() && fields.exif != zencodec::exif::ExifPolicy::DISCARD_ALL;

    if keeps_icc || keeps_orientation || keeps_cicp || keeps_hdr || keeps_xmp || keeps_exif {
        return Err(refuse());
    }
    Ok(())
}

fn retains_icc(profile: Option<&[u8]>, policy: zencodec::MetadataPolicy) -> bool {
    use zencodec::IccRetention;
    profile.is_some_and(|icc| match policy.fields().icc {
        IccRetention::Drop => false,
        IccRetention::KeepNonSrgb => !zenpixels::icc::IccIdentification::is_common_srgb(icc),
        _ => true,
    })
}

#[cfg(all(test, feature = "convert"))]
mod raw_narrowing_tests {
    #[cfg(feature = "pnm")]
    #[test]
    fn raw_encode_drops_dead_alpha_and_keeps_live_alpha() {
        use zencodec::encode::{EncodeJob as _, Encoder as _, EncoderConfig as _};
        use zenpixels::{PixelView, formats};

        // Opaque RGBA8 (alpha all 255; RGBA8_SRGB carries AlphaMode::Straight,
        // so the lane scan must prove it dead).
        let opaque: alloc::vec::Vec<u8> = (0..4 * 4).flat_map(|i| [i as u8, 10, 20, 255]).collect();
        let desc = &formats::RGBA8_SRGB;
        let slice = PixelView::new(&opaque, 4, 4, 16, desc).unwrap();
        let out = crate::codec::pnm_codec::PnmEncoderConfig::new()
            .job()
            .encoder()
            .unwrap()
            .encode(slice)
            .unwrap();
        // PPM magic "P6" — the dead alpha lane was dropped (PAM is "P7").
        assert_eq!(&out.data()[..2], b"P6", "dead alpha must narrow to PPM");

        // Live alpha must NOT be narrowed.
        let live: alloc::vec::Vec<u8> = (0..4 * 4)
            .flat_map(|i| [i as u8, 10, 20, i as u8])
            .collect();
        let slice = PixelView::new(&live, 4, 4, 16, desc).unwrap();
        let out = crate::codec::pnm_codec::PnmEncoderConfig::new()
            .job()
            .encoder()
            .unwrap()
            .encode(slice)
            .unwrap();
        assert_eq!(&out.data()[..2], b"P7", "live alpha must stay PAM");
    }
}

#[cfg(all(test, feature = "rgb", feature = "imgref"))]
mod tests {

    use alloc::vec;

    use super::*;
    #[cfg(any(
        feature = "pnm",
        feature = "farbfeld",
        feature = "bmp",
        feature = "qoi"
    ))]
    use zencodec::decode::DecoderConfig;
    #[cfg(any(feature = "pnm", feature = "farbfeld", feature = "qoi"))]
    use zencodec::decode::{Decode, DecodeJob};
    #[cfg(any(
        feature = "pnm",
        feature = "farbfeld",
        feature = "tga",
        feature = "qoi",
        feature = "hdr"
    ))]
    use zencodec::encode::Encoder;
    #[cfg(any(feature = "pnm", feature = "farbfeld", feature = "qoi"))]
    use zencodec::encode::{EncodeJob, EncoderConfig};

    /// Helper: encode via the four-layer flow (type-erased).
    #[cfg(feature = "pnm")]
    fn encode_pixels(slice: PixelView<'_>) -> EncodeOutput {
        let config = PnmEncoderConfig::new();
        config.job().encoder().unwrap().encode(slice).unwrap()
    }

    trait DefaultTestColor: zenpixels::PixelElement {
        fn test_color() -> ColorSpace;
    }
    impl DefaultTestColor for rgb::Rgb<u8> {
        fn test_color() -> ColorSpace {
            ColorSpace::SRGB
        }
    }
    impl DefaultTestColor for rgb::Rgba<u8> {
        fn test_color() -> ColorSpace {
            ColorSpace::SRGB_ALPHA
        }
    }
    impl DefaultTestColor for rgb::alt::BGRA<u8> {
        fn test_color() -> ColorSpace {
            ColorSpace::SRGB_ALPHA
        }
    }
    impl DefaultTestColor for rgb::Gray<u8> {
        fn test_color() -> ColorSpace {
            ColorSpace::GRAY_SRGB
        }
    }
    impl DefaultTestColor for rgb::Rgb<f32> {
        fn test_color() -> ColorSpace {
            ColorSpace::LINEAR_SRGB
        }
    }
    impl DefaultTestColor for rgb::Gray<f32> {
        fn test_color() -> ColorSpace {
            ColorSpace::GRAY_LINEAR
        }
    }
    fn view<P: DefaultTestColor>(img: &imgref::ImgVec<P>) -> PixelView<'_> {
        PixelView::from_imgref(img.as_ref(), P::test_color()).unwrap()
    }

    #[cfg(feature = "pnm")]
    #[test]
    fn fidelity_is_always_lossless() {
        use zencodec::encode::Fidelity;
        // zenbitmaps formats are lossless-only: every Fidelity request resolves
        // to Lossless (the zencodec 0.1.25 default bridge, driven by
        // is_lossless() == Some(true)). A lossy target is best-effort lossless.
        assert_eq!(
            PnmEncoderConfig::new().resolved_target_fidelity(),
            Some(Fidelity::Lossless)
        );
        assert_eq!(
            PnmEncoderConfig::new()
                .with_fidelity(Fidelity::codec_quality(50.0))
                .resolved_target_fidelity(),
            Some(Fidelity::Lossless)
        );
        assert_eq!(
            PnmEncoderConfig::new()
                .with_fidelity(Fidelity::butteraugli(1.0))
                .resolved_target_fidelity(),
            Some(Fidelity::Lossless)
        );
    }

    /// Helper: decode via the four-layer flow.
    #[cfg(feature = "pnm")]
    fn decode_bytes(data: &[u8]) -> DecodeOutput {
        let config = PnmDecoderConfig::new();
        config
            .job()
            .decoder(Cow::Borrowed(data), &[])
            .unwrap()
            .decode()
            .unwrap()
    }

    #[cfg(feature = "pnm")]
    #[test]
    fn encode_decode_rgb8_roundtrip() {
        let pixels = vec![
            rgb::Rgb { r: 255, g: 0, b: 0 },
            rgb::Rgb { r: 0, g: 255, b: 0 },
            rgb::Rgb { r: 0, g: 0, b: 255 },
            rgb::Rgb {
                r: 128,
                g: 128,
                b: 128,
            },
        ];
        let img = imgref::ImgVec::new(pixels.clone(), 2, 2);
        let output = encode_pixels(view(&img));
        assert_eq!(output.format(), ImageFormat::Pnm);

        let decoded = decode_bytes(output.data());
        assert_eq!(decoded.width(), 2);
        assert_eq!(decoded.height(), 2);
        let buf = decoded.into_buffer();
        let rgb_img = buf.as_view().as_imgref::<rgb::Rgb<u8>>().unwrap();
        assert_eq!(rgb_img.buf(), &pixels);
    }

    #[cfg(feature = "pnm")]
    #[test]
    fn encode_decode_gray8_roundtrip() {
        let pixels = vec![
            rgb::Gray::new(0u8),
            rgb::Gray::new(128),
            rgb::Gray::new(255),
            rgb::Gray::new(64),
        ];
        let img = imgref::ImgVec::new(pixels.clone(), 2, 2);
        let output = encode_pixels(view(&img));

        let decoded = decode_bytes(output.data());
        let buf = decoded.into_buffer();
        let gray_img = buf.as_view().as_imgref::<rgb::Gray<u8>>().unwrap();
        assert_eq!(gray_img.buf(), &pixels);
    }

    #[cfg(feature = "pnm")]
    #[test]
    fn encode_decode_rgba8_roundtrip() {
        let pixels = vec![
            rgb::Rgba {
                r: 255,
                g: 0,
                b: 0,
                a: 255,
            },
            rgb::Rgba {
                r: 0,
                g: 255,
                b: 0,
                a: 128,
            },
            rgb::Rgba {
                r: 0,
                g: 0,
                b: 255,
                a: 0,
            },
            rgb::Rgba {
                r: 128,
                g: 128,
                b: 128,
                a: 255,
            },
        ];
        let img = imgref::ImgVec::new(pixels.clone(), 2, 2);
        let output = encode_pixels(view(&img));

        let decoded = decode_bytes(output.data());
        assert!(decoded.has_alpha());
        let buf = decoded.into_buffer();
        let rgba_img = buf.as_view().as_imgref::<rgb::Rgba<u8>>().unwrap();
        assert_eq!(rgba_img.buf(), &pixels);
    }

    #[cfg(feature = "pnm")]
    #[test]
    fn encode_bgra8_no_double_swizzle() {
        // BGRA encode should go directly to PPM via zenbitmaps's native BGRA→RGB
        // path, not through the default trait BGRA→RGBA→PAM path.
        let pixels = vec![
            rgb::alt::BGRA {
                b: 0,
                g: 0,
                r: 255,
                a: 255,
            },
            rgb::alt::BGRA {
                b: 0,
                g: 255,
                r: 0,
                a: 255,
            },
            rgb::alt::BGRA {
                b: 255,
                g: 0,
                r: 0,
                a: 255,
            },
            rgb::alt::BGRA {
                b: 128,
                g: 128,
                r: 128,
                a: 255,
            },
        ];
        let img = imgref::ImgVec::new(pixels, 2, 2);
        let output = encode_pixels(view(&img));

        let decoded = decode_bytes(output.data());
        let buf = decoded.into_buffer();
        #[cfg(feature = "convert")]
        {
            let rgb_img = buf.as_view().as_imgref::<rgb::Rgb<u8>>().unwrap();
            let rgb_buf = rgb_img.buf();
            assert_eq!(rgb_buf[0], rgb::Rgb { r: 255, g: 0, b: 0 });
            assert_eq!(rgb_buf[1], rgb::Rgb { r: 0, g: 255, b: 0 });
            assert_eq!(rgb_buf[2], rgb::Rgb { r: 0, g: 0, b: 255 });
            assert_eq!(
                rgb_buf[3],
                rgb::Rgb {
                    r: 128,
                    g: 128,
                    b: 128
                }
            );
        }
        #[cfg(not(feature = "convert"))]
        {
            let rgba_img = buf.as_view().as_imgref::<rgb::Rgba<u8>>().unwrap();
            let rgba_buf = rgba_img.buf();
            assert_eq!(
                rgba_buf[0],
                rgb::Rgba {
                    r: 255,
                    g: 0,
                    b: 0,
                    a: 255
                }
            );
            assert_eq!(
                rgba_buf[1],
                rgb::Rgba {
                    r: 0,
                    g: 255,
                    b: 0,
                    a: 255
                }
            );
            assert_eq!(
                rgba_buf[2],
                rgb::Rgba {
                    r: 0,
                    g: 0,
                    b: 255,
                    a: 255
                }
            );
            assert_eq!(
                rgba_buf[3],
                rgb::Rgba {
                    r: 128,
                    g: 128,
                    b: 128,
                    a: 255
                }
            );
        }
    }

    #[cfg(feature = "pnm")]
    #[test]
    fn probe_extracts_info() {
        let pixels = vec![rgb::Rgb::<u8> { r: 1, g: 2, b: 3 }; 6];
        let img = imgref::ImgVec::new(pixels, 3, 2);
        let output = encode_pixels(view(&img));

        let dec = PnmDecoderConfig::new();
        let info = dec.job().probe(output.data()).unwrap();
        assert_eq!(info.width, 3);
        assert_eq!(info.height, 2);
        assert_eq!(info.format, ImageFormat::Pnm);
        assert!(!info.has_alpha);
    }

    #[cfg(feature = "pnm")]
    #[test]
    fn capabilities_are_correct() {
        let enc_caps = PnmEncoderConfig::capabilities();
        assert!(enc_caps.native_gray());
        assert!(enc_caps.native_alpha());
        assert!(enc_caps.native_f32());
        assert!(enc_caps.hdr());
        assert!(enc_caps.lossless());
        assert!(enc_caps.stop());
        assert!(enc_caps.enforces_max_pixels());
        assert!(!enc_caps.icc());
        assert!(!enc_caps.lossy());

        let dec_caps = PnmDecoderConfig::capabilities();
        assert!(dec_caps.native_gray());
        assert!(dec_caps.native_alpha());
        assert!(dec_caps.native_16bit());
        assert!(dec_caps.native_f32());
        assert!(dec_caps.hdr());
        assert!(dec_caps.cheap_probe());
        assert!(dec_caps.stop());
        assert!(dec_caps.enforces_max_pixels());
        assert!(!dec_caps.icc());
    }

    #[cfg(feature = "pnm")]
    #[test]
    fn with_limits_propagates() {
        let limits = ResourceLimits::none()
            .with_max_width(10)
            .with_max_height(10);

        let big_pixels = vec![rgb::Rgb::<u8> { r: 0, g: 0, b: 0 }; 100 * 100];
        let img = imgref::ImgVec::new(big_pixels, 100, 100);
        let output = encode_pixels(view(&img));

        let dec = PnmDecoderConfig::new();
        let result = dec
            .job()
            .with_limits(limits)
            .decoder(Cow::Borrowed(output.data()), &[])
            .unwrap()
            .decode();
        assert!(result.is_err());
    }

    #[cfg(feature = "pnm")]
    #[test]
    fn decode_rgb_pixel_data() {
        let pixels = vec![
            rgb::Rgb::<u8> { r: 255, g: 0, b: 0 },
            rgb::Rgb { r: 0, g: 255, b: 0 },
            rgb::Rgb { r: 0, g: 0, b: 255 },
            rgb::Rgb {
                r: 128,
                g: 128,
                b: 128,
            },
        ];
        let img = imgref::ImgVec::new(pixels, 2, 2);
        let output = encode_pixels(view(&img));

        let decoded = decode_bytes(output.data());
        // Verify pixel data through PixelSlice
        let ps = decoded.pixels();
        assert_eq!(ps.width(), 2);
        assert_eq!(ps.height(), 2);
        // First pixel should be red (255, 0, 0)
        let row0 = ps.row(0);
        assert_eq!(row0[0], 255); // R
        assert_eq!(row0[1], 0); // G
        assert_eq!(row0[2], 0); // B
    }

    #[cfg(feature = "pnm")]
    #[test]
    fn encode_decode_rgb_f32_roundtrip() {
        let pixels = vec![
            rgb::Rgb {
                r: 0.0f32,
                g: 0.5,
                b: 1.0,
            },
            rgb::Rgb {
                r: 0.25,
                g: 0.75,
                b: 0.125,
            },
            rgb::Rgb {
                r: 1.0,
                g: 0.0,
                b: 0.0,
            },
            rgb::Rgb {
                r: 0.5,
                g: 0.5,
                b: 0.5,
            },
        ];
        let img = imgref::ImgVec::new(pixels, 2, 2);
        let output = encode_pixels(view(&img));
        assert_eq!(output.format(), ImageFormat::Pnm);

        let decoded = decode_bytes(output.data());
        // RgbF32 gets promoted to RgbaF32 in the decode path
        assert_eq!(decoded.width(), 2);
        assert_eq!(decoded.height(), 2);
    }

    #[cfg(feature = "pnm")]
    #[test]
    fn encode_decode_gray_f32_roundtrip() {
        let pixels = vec![
            rgb::Gray::new(0.0f32),
            rgb::Gray::new(0.25),
            rgb::Gray::new(0.5),
            rgb::Gray::new(1.0),
        ];
        let img = imgref::ImgVec::new(pixels, 2, 2);
        let output = encode_pixels(view(&img));

        let decoded = decode_bytes(output.data());
        assert_eq!(decoded.width(), 2);
        assert_eq!(decoded.height(), 2);
    }

    #[cfg(feature = "pnm")]
    #[test]
    fn encoding_clone_send_sync() {
        fn assert_traits<T: Clone + Send + Sync>() {}
        assert_traits::<PnmEncoderConfig>();
    }

    #[cfg(feature = "pnm")]
    #[test]
    fn decoding_clone_send_sync() {
        fn assert_traits<T: Clone + Send + Sync>() {}
        assert_traits::<PnmDecoderConfig>();
    }

    #[cfg(feature = "pnm")]
    #[test]
    fn output_info_matches_decode() {
        let pixels = vec![rgb::Rgb::<u8> { r: 1, g: 2, b: 3 }; 6];
        let img = imgref::ImgVec::new(pixels, 3, 2);
        let output = encode_pixels(view(&img));

        let dec = PnmDecoderConfig::new();
        let info = dec.job().output_info(output.data()).unwrap();
        assert_eq!(info.width, 3);
        assert_eq!(info.height, 2);

        let decoded = decode_bytes(output.data());
        assert_eq!(decoded.width(), info.width);
        assert_eq!(decoded.height(), info.height);
    }

    #[cfg(feature = "pnm")]
    #[test]
    fn four_layer_encode_flow() {
        let pixels = vec![
            rgb::Rgb::<u8> { r: 255, g: 0, b: 0 },
            rgb::Rgb { r: 0, g: 255, b: 0 },
            rgb::Rgb { r: 0, g: 0, b: 255 },
            rgb::Rgb {
                r: 128,
                g: 128,
                b: 128,
            },
        ];
        let img = imgref::ImgVec::new(pixels, 2, 2);
        let config = PnmEncoderConfig::new();

        let slice = view(&img);
        let output = config.job().encoder().unwrap().encode(slice).unwrap();
        assert_eq!(output.format(), ImageFormat::Pnm);
        assert!(!output.data().is_empty());
    }

    #[cfg(feature = "pnm")]
    #[test]
    fn four_layer_decode_flow() {
        let pixels = vec![
            rgb::Rgb::<u8> {
                r: 100,
                g: 200,
                b: 50
            };
            4
        ];
        let img = imgref::ImgVec::new(pixels, 2, 2);
        let output = encode_pixels(view(&img));

        let config = PnmDecoderConfig::new();
        let decoded = config
            .job()
            .decoder(Cow::Borrowed(output.data()), &[])
            .unwrap()
            .decode()
            .unwrap();
        assert_eq!(decoded.width(), 2);
        assert_eq!(decoded.height(), 2);
    }

    /// Decoding under `AllocPreference::Fallible` (the `try_reserve` path) and
    /// `Infallible` (the `vec!` path) must each produce pixels byte-identical to
    /// the default (`CodecDefault`) decode — the allocation preference changes
    /// *how* the buffer is obtained, never *what* it contains.
    #[cfg(feature = "pnm")]
    #[test]
    fn fallible_alloc_decode_matches_default_pnm() {
        use zencodec::ResourceLimits;
        use zencodec::resources::AllocPreference;

        // Decode `encoded` with a PnmDecoder under the given preference and
        // return the raw decoded bytes (format-agnostic).
        let decode_bytes = |encoded: &[u8], pref: Option<AllocPreference>| -> Vec<u8> {
            let job = PnmDecoderConfig::new().job();
            let job = match pref {
                Some(p) => {
                    job.with_limits(ResourceLimits::none().with_prefer_fallible_allocations(p))
                }
                None => job,
            };
            let out = job
                .decoder(Cow::Borrowed(encoded), &[])
                .unwrap()
                .decode()
                .unwrap();
            out.into_buffer()
                .as_view()
                .to_contiguous_bytes()
                .unwrap()
                .to_vec()
        };

        let assert_all_modes_agree = |encoded: &[u8]| {
            let default = decode_bytes(encoded, None); // CodecDefault
            let fallible = decode_bytes(encoded, Some(AllocPreference::Fallible));
            let infallible = decode_bytes(encoded, Some(AllocPreference::Infallible));
            assert_eq!(
                default, fallible,
                "Fallible PNM decode must be byte-identical to the default decode"
            );
            assert_eq!(
                default, infallible,
                "Infallible PNM decode must be byte-identical to the default decode"
            );
        };

        // (1) RGB8 PPM (maxval 255) → the borrowed passthrough fast path.
        let rgb8: Vec<rgb::Rgb<u8>> = (0..(4 * 3))
            .map(|i| rgb::Rgb {
                r: (i % 251) as u8,
                g: ((i * 7) % 253) as u8,
                b: ((i * 13) % 249) as u8,
            })
            .collect();
        let img8 = imgref::ImgVec::new(rgb8, 4, 3);
        let enc8 = encode_pixels(view(&img8));
        assert_all_modes_agree(enc8.data());

        // (2) ASCII PGM (P2) with maxval != 255 → the owned
        //     `decode_ascii_samples` allocation path (distinct from the
        //     passthrough), so an explicit override actually exercises the
        //     fallible helper.
        let ascii_pgm = b"P2 3 2 100 0 25 50 75 100 50\n";
        assert_all_modes_agree(ascii_pgm);
    }

    #[cfg(feature = "pnm")]
    #[cfg(feature = "qoi")]
    #[test]
    fn fallible_alloc_decode_matches_default_qoi() {
        use zencodec::ResourceLimits;
        use zencodec::encode::{EncodeJob, Encoder, EncoderConfig};
        use zencodec::resources::AllocPreference;

        let pixels: Vec<rgb::Rgba<u8>> = (0..(5 * 4))
            .map(|i| rgb::Rgba {
                r: (i % 251) as u8,
                g: ((i * 7) % 253) as u8,
                b: ((i * 13) % 249) as u8,
                a: ((i * 17) % 255) as u8,
            })
            .collect();
        let img = imgref::ImgVec::new(pixels, 5, 4);
        let encoded = QoiEncoderConfig::new()
            .job()
            .encoder()
            .unwrap()
            .encode(view(&img))
            .unwrap();

        let decode_bytes = |pref: Option<AllocPreference>| -> Vec<u8> {
            let job = QoiDecoderConfig::new().job();
            let job = match pref {
                Some(p) => {
                    job.with_limits(ResourceLimits::none().with_prefer_fallible_allocations(p))
                }
                None => job,
            };
            let out = job
                .decoder(Cow::Borrowed(encoded.data()), &[])
                .unwrap()
                .decode()
                .unwrap();
            out.into_buffer()
                .as_view()
                .to_contiguous_bytes()
                .unwrap()
                .to_vec()
        };

        let default = decode_bytes(None);
        let fallible = decode_bytes(Some(AllocPreference::Fallible));
        let infallible = decode_bytes(Some(AllocPreference::Infallible));
        assert_eq!(
            default, fallible,
            "Fallible QOI decode must be byte-identical to the default decode"
        );
        assert_eq!(
            default, infallible,
            "Infallible QOI decode must be byte-identical to the default decode"
        );
    }

    #[cfg(feature = "farbfeld")]
    #[test]
    fn farbfeld_decode_has_alpha() {
        // Farbfeld is always RGBA16 — decoded output must report has_alpha: true.
        let pixels = vec![
            rgb::Rgba::<u8> {
                r: 255,
                g: 0,
                b: 0,
                a: 128,
            },
            rgb::Rgba {
                r: 0,
                g: 255,
                b: 0,
                a: 255,
            },
            rgb::Rgba {
                r: 0,
                g: 0,
                b: 255,
                a: 0,
            },
            rgb::Rgba {
                r: 128,
                g: 128,
                b: 128,
                a: 255,
            },
        ];
        let img = imgref::ImgVec::new(pixels, 2, 2);
        let ff_config = FarbfeldEncoderConfig::new();
        let encoded = ff_config
            .job()
            .encoder()
            .unwrap()
            .encode(view(&img))
            .unwrap();
        assert_eq!(encoded.format(), ImageFormat::Farbfeld);

        let dec_config = FarbfeldDecoderConfig::new();
        let decoded = dec_config
            .job()
            .decoder(Cow::Borrowed(encoded.data()), &[])
            .unwrap()
            .decode()
            .unwrap();
        assert!(
            decoded.has_alpha(),
            "farbfeld RGBA16 decode must report has_alpha"
        );
    }

    #[cfg(feature = "farbfeld")]
    #[test]
    fn farbfeld_probe_has_alpha() {
        // Farbfeld probe should also report has_alpha: true.
        let pixels = vec![
            rgb::Rgba::<u8> {
                r: 1,
                g: 2,
                b: 3,
                a: 4
            };
            4
        ];
        let img = imgref::ImgVec::new(pixels, 2, 2);
        let encoded = FarbfeldEncoderConfig::new()
            .job()
            .encoder()
            .unwrap()
            .encode(view(&img))
            .unwrap();

        let info = FarbfeldDecoderConfig::new()
            .job()
            .probe(encoded.data())
            .unwrap();
        assert!(info.has_alpha, "farbfeld probe must report has_alpha");
    }

    #[cfg(feature = "qoi")]
    #[test]
    fn qoi_encode_decode_rgb8_roundtrip() {
        let pixels = vec![
            rgb::Rgb { r: 255, g: 0, b: 0 },
            rgb::Rgb { r: 0, g: 255, b: 0 },
            rgb::Rgb { r: 0, g: 0, b: 255 },
            rgb::Rgb {
                r: 42,
                g: 42,
                b: 42,
            },
        ];
        let img = imgref::ImgVec::new(pixels.clone(), 2, 2);
        let encoded = QoiEncoderConfig::new()
            .job()
            .encoder()
            .unwrap()
            .encode(view(&img))
            .unwrap();
        assert_eq!(encoded.format(), ImageFormat::Qoi);

        let decoded = QoiDecoderConfig::new()
            .job()
            .decoder(Cow::Borrowed(encoded.data()), &[])
            .unwrap()
            .decode()
            .unwrap();
        let buf = decoded.into_buffer();
        let rgb_img = buf.as_view().as_imgref::<rgb::Rgb<u8>>().unwrap();
        assert_eq!(rgb_img.buf(), &pixels);
    }

    // Regression (fuzz farm 2026-06): the load-bearing reduction narrows
    // chroma-free RGB down to Gray8, but QOI and BMP have no grayscale
    // encode path. A blind reduction turned an encodable all-gray RGB
    // buffer into an `UnsupportedVariant` error (the `qoi_with_limits_*`
    // tests panicked on `.unwrap()`). The codec-aware `reduce_for_raw_encode`
    // predicate must forbid the →Gray narrowing for these two formats.
    #[cfg(feature = "qoi")]
    #[test]
    fn qoi_all_gray_rgb_not_narrowed_to_unencodable_gray() {
        use zencodec::decode::{Decode, DecodeJob, DecoderConfig};
        use zencodec::encode::{EncodeJob, Encoder, EncoderConfig};

        let pixels = vec![
            rgb::Rgb::<u8> {
                r: 0x42,
                g: 0x42,
                b: 0x42,
            };
            100
        ];
        let img = imgref::ImgVec::new(pixels.clone(), 10, 10);
        let encoded = QoiEncoderConfig::new()
            .job()
            .encoder()
            .unwrap()
            .encode(view(&img))
            .expect("all-gray RGB must encode as QOI RGB, not narrow to unencodable Gray8");
        // Round-trips bit-exactly as RGB (QOI has no grayscale layout).
        let decoded = QoiDecoderConfig::new()
            .job()
            .decoder(Cow::Borrowed(encoded.data()), &[])
            .unwrap()
            .decode()
            .unwrap();
        let buf = decoded.into_buffer();
        let rgb_img = buf.as_view().as_imgref::<rgb::Rgb<u8>>().unwrap();
        assert_eq!(rgb_img.buf(), &pixels);
    }

    #[cfg(feature = "bmp")]
    #[test]
    fn bmp_all_gray_rgb_not_narrowed_to_unencodable_gray() {
        use zencodec::decode::{Decode, DecodeJob, DecoderConfig};
        use zencodec::encode::{EncodeJob, Encoder, EncoderConfig};

        let pixels = vec![
            rgb::Rgb::<u8> {
                r: 0x42,
                g: 0x42,
                b: 0x42,
            };
            100
        ];
        let img = imgref::ImgVec::new(pixels, 10, 10);
        // Must not fail with UnsupportedVariant (BMP encodes 24-bit RGB,
        // not grayscale — the reduction must stay RGB).
        let encoded = BmpEncoderConfig::new()
            .job()
            .encoder()
            .unwrap()
            .encode(view(&img))
            .expect("all-gray RGB must encode as 24-bit BMP, not narrow to unencodable Gray8");
        // Decodes without error; every output byte is the gray level
        // regardless of whether decode reports Gray8 or RGB.
        let decoded = BmpDecoderConfig::new()
            .job()
            .decoder(Cow::Borrowed(encoded.data()), &[])
            .unwrap()
            .decode()
            .unwrap();
        let buf = decoded.into_buffer();
        assert!(
            buf.as_view()
                .to_contiguous_bytes()
                .unwrap()
                .iter()
                .all(|&b| b == 0x42),
            "every decoded sample must be the 0x42 gray level"
        );
    }

    #[cfg(feature = "qoi")]
    #[test]
    fn qoi_encode_decode_rgba8_roundtrip() {
        let pixels = vec![
            rgb::Rgba {
                r: 255,
                g: 0,
                b: 0,
                a: 255,
            },
            rgb::Rgba {
                r: 0,
                g: 255,
                b: 0,
                a: 128,
            },
            rgb::Rgba {
                r: 0,
                g: 0,
                b: 255,
                a: 0,
            },
            rgb::Rgba {
                r: 42,
                g: 42,
                b: 42,
                a: 200,
            },
        ];
        let img = imgref::ImgVec::new(pixels.clone(), 2, 2);
        let encoded = QoiEncoderConfig::new()
            .job()
            .encoder()
            .unwrap()
            .encode(view(&img))
            .unwrap();

        let decoded = QoiDecoderConfig::new()
            .job()
            .decoder(Cow::Borrowed(encoded.data()), &[])
            .unwrap()
            .decode()
            .unwrap();
        assert!(decoded.has_alpha());
        let buf = decoded.into_buffer();
        let rgba_img = buf.as_view().as_imgref::<rgb::Rgba<u8>>().unwrap();
        assert_eq!(rgba_img.buf(), &pixels);
    }

    #[cfg(feature = "qoi")]
    #[test]
    fn qoi_probe_extracts_info() {
        let pixels = vec![
            rgb::Rgba::<u8> {
                r: 1,
                g: 2,
                b: 3,
                a: 4
            };
            4
        ];
        let img = imgref::ImgVec::new(pixels, 2, 2);
        let encoded = QoiEncoderConfig::new()
            .job()
            .encoder()
            .unwrap()
            .encode(view(&img))
            .unwrap();

        let info = QoiDecoderConfig::new().job().probe(encoded.data()).unwrap();
        assert_eq!(info.width, 2);
        assert_eq!(info.height, 2);
        assert!(info.has_alpha);
        assert_eq!(info.source_color.bit_depth, Some(8));
    }

    #[cfg(feature = "qoi")]
    #[test]
    fn qoi_streaming_decode_rgb() {
        use zencodec::decode::{DecodeJob, DecoderConfig, StreamingDecode};

        let pixels = vec![
            rgb::Rgb {
                r: 255u8,
                g: 0,
                b: 0,
            },
            rgb::Rgb { r: 0, g: 255, b: 0 },
            rgb::Rgb { r: 0, g: 0, b: 255 },
            rgb::Rgb {
                r: 42,
                g: 42,
                b: 42,
            },
        ];
        let img = imgref::ImgVec::new(pixels.clone(), 2, 2);
        let encoded = QoiEncoderConfig::new()
            .job()
            .encoder()
            .unwrap()
            .encode(view(&img))
            .unwrap();

        let mut stream = QoiDecoderConfig::new()
            .job()
            .streaming_decoder(Cow::Borrowed(encoded.data()), &[])
            .unwrap();

        assert_eq!(stream.info().width, 2);
        assert_eq!(stream.info().height, 2);

        // Row 0
        let (y, batch) = stream.next_batch().unwrap().unwrap();
        assert_eq!(y, 0);
        assert_eq!(batch.height(), 1);
        assert_eq!(batch.width(), 2);
        let row0 = batch.to_contiguous_bytes().unwrap();
        assert_eq!(&row0[..], &[255, 0, 0, 0, 255, 0]);

        // Row 1
        let (y, batch) = stream.next_batch().unwrap().unwrap();
        assert_eq!(y, 1);
        let row1 = batch.to_contiguous_bytes().unwrap();
        assert_eq!(&row1[..], &[0, 0, 255, 42, 42, 42]);

        // Done
        assert!(stream.next_batch().unwrap().is_none());
    }

    #[cfg(feature = "qoi")]
    #[test]
    fn qoi_streaming_encode_roundtrip() {
        use zencodec::encode::{EncodeDeclaration, EncodeJob, EncoderConfig, RowEncoder};

        let row0: Vec<rgb::Rgb<u8>> = vec![
            rgb::Rgb {
                r: 10u8,
                g: 20,
                b: 30,
            },
            rgb::Rgb {
                r: 40,
                g: 50,
                b: 60,
            },
        ];
        let row1: Vec<rgb::Rgb<u8>> = vec![
            rgb::Rgb {
                r: 70u8,
                g: 80,
                b: 90,
            },
            rgb::Rgb {
                r: 100,
                g: 110,
                b: 120,
            },
        ];

        let decl = EncodeDeclaration::new(2, 2, PixelFormat::RGB8_SRGB);
        let mut encoder = QoiEncoderConfig::new().job().row_encoder(&decl).unwrap();

        let img0 = imgref::ImgVec::new(row0.clone(), 2, 1);
        encoder.push_rows(view(&img0)).unwrap();

        let img1 = imgref::ImgVec::new(row1.clone(), 2, 1);
        encoder.push_rows(view(&img1)).unwrap();

        let output = encoder.finish().unwrap();
        assert_eq!(output.format(), ImageFormat::Qoi);

        // Decode and verify
        let decoded = QoiDecoderConfig::new()
            .job()
            .decoder(Cow::Borrowed(output.data()), &[])
            .unwrap()
            .decode()
            .unwrap();
        let buf = decoded.into_buffer();
        let result = buf.as_view().as_imgref::<rgb::Rgb<u8>>().unwrap();
        assert_eq!(result.width(), 2);
        assert_eq!(result.height(), 2);
        let all_pixels: Vec<rgb::Rgb<u8>> = row0.into_iter().chain(row1).collect();
        assert_eq!(result.buf(), &all_pixels);
    }

    #[cfg(feature = "pnm")]
    #[test]
    fn pnm_decode_descriptors_include_deep_integer_layouts() {
        let descs = PnmDecoderConfig::supported_pixel_formats();
        for descriptor in [
            PixelFormat::GRAY16_SRGB,
            PixelFormat::RGB16_SRGB,
            PixelFormat::RGBA16_SRGB,
        ] {
            assert!(descs.contains(&descriptor), "missing {descriptor:?}");
        }
    }

    // ── QOI zencodec trait tests ────────────────────────────────────────

    #[cfg(feature = "qoi")]
    #[test]
    fn qoi_capabilities_correct() {
        use zencodec::decode::DecoderConfig;
        use zencodec::encode::EncoderConfig;

        let enc_caps = QoiEncoderConfig::capabilities();
        assert!(enc_caps.lossless());
        assert!(enc_caps.native_alpha());
        assert!(enc_caps.stop());
        assert!(!enc_caps.native_gray());
        assert!(!enc_caps.native_f32());

        let dec_caps = QoiDecoderConfig::capabilities();
        assert!(dec_caps.cheap_probe());
        assert!(dec_caps.native_alpha());
        assert!(dec_caps.streaming());
        assert!(dec_caps.stop());
        assert!(!dec_caps.native_gray());
    }

    #[cfg(feature = "qoi")]
    #[test]
    fn qoi_encode_descriptors() {
        use zencodec::encode::EncoderConfig;
        let descs = QoiEncoderConfig::supported_pixel_formats();
        assert!(descs.contains(&PixelFormat::RGB8_SRGB));
        assert!(descs.contains(&PixelFormat::RGBA8_SRGB));
        assert!(descs.contains(&PixelFormat::BGRA8_SRGB));
        assert!(!descs.contains(&PixelFormat::GRAY8_SRGB));
    }

    #[cfg(feature = "qoi")]
    #[test]
    fn qoi_decode_descriptors() {
        use zencodec::decode::DecoderConfig;
        let descs = QoiDecoderConfig::supported_pixel_formats();
        assert!(descs.contains(&PixelFormat::RGB8_SRGB));
        assert!(descs.contains(&PixelFormat::RGBA8_SRGB));
        assert!(!descs.contains(&PixelFormat::BGRA8_SRGB));
    }

    #[cfg(feature = "qoi")]
    #[test]
    fn qoi_output_info() {
        use zencodec::decode::{DecodeJob, DecoderConfig};
        use zencodec::encode::{EncodeJob, Encoder, EncoderConfig};

        let pixels = vec![
            rgb::Rgba::<u8> {
                r: 1,
                g: 2,
                b: 3,
                a: 4
            };
            4
        ];
        let img = imgref::ImgVec::new(pixels, 2, 2);
        let encoded = QoiEncoderConfig::new()
            .job()
            .encoder()
            .unwrap()
            .encode(view(&img))
            .unwrap();

        let info = QoiDecoderConfig::new()
            .job()
            .output_info(encoded.data())
            .unwrap();
        assert_eq!(info.width, 2);
        assert_eq!(info.height, 2);
        assert!(info.has_alpha);
        assert_eq!(info.native_format, PixelFormat::RGBA8_SRGB);
    }

    #[cfg(feature = "qoi")]
    #[test]
    fn qoi_animation_rejected() {
        use zencodec::decode::{DecodeJob, DecoderConfig};
        use zencodec::encode::{EncodeJob, EncoderConfig};

        // Animation encode
        let result = QoiEncoderConfig::new().job().animation_frame_encoder();
        assert!(result.is_err());

        // Animation decode
        let pixels = vec![rgb::Rgb::<u8> { r: 0, g: 0, b: 0 }; 1];
        let img = imgref::ImgVec::new(pixels, 1, 1);
        let encoded = QoiEncoderConfig::new()
            .job()
            .encoder()
            .unwrap()
            .encode(view(&img))
            .unwrap();
        let result = QoiDecoderConfig::new()
            .job()
            .animation_frame_decoder(Cow::Borrowed(encoded.data()), &[]);
        assert!(result.is_err());
    }

    #[cfg(feature = "qoi")]
    #[test]
    fn qoi_with_limits_decode() {
        use zencodec::decode::{Decode, DecodeJob, DecoderConfig};
        use zencodec::encode::{EncodeJob, Encoder, EncoderConfig};

        let pixels = vec![rgb::Rgb::<u8> { r: 0, g: 0, b: 0 }; 100];
        let img = imgref::ImgVec::new(pixels, 10, 10);
        let encoded = QoiEncoderConfig::new()
            .job()
            .encoder()
            .unwrap()
            .encode(view(&img))
            .unwrap();

        // max_width too small
        let limits = ResourceLimits::none().with_max_width(5);
        let result = QoiDecoderConfig::new()
            .job()
            .with_limits(limits)
            .decoder(Cow::Borrowed(encoded.data()), &[])
            .unwrap()
            .decode();
        assert!(result.is_err());
    }

    #[cfg(feature = "qoi")]
    #[test]
    fn qoi_with_limits_streaming() {
        use zencodec::decode::{DecodeJob, DecoderConfig};
        use zencodec::encode::{EncodeJob, Encoder, EncoderConfig};

        let pixels = vec![rgb::Rgb::<u8> { r: 0, g: 0, b: 0 }; 100];
        let img = imgref::ImgVec::new(pixels, 10, 10);
        let encoded = QoiEncoderConfig::new()
            .job()
            .encoder()
            .unwrap()
            .encode(view(&img))
            .unwrap();

        // max_height too small — should fail at streaming_decoder creation
        let limits = ResourceLimits::none().with_max_height(5);
        let result = QoiDecoderConfig::new()
            .job()
            .with_limits(limits)
            .streaming_decoder(Cow::Borrowed(encoded.data()), &[]);
        assert!(result.is_err());
    }

    #[cfg(feature = "qoi")]
    #[test]
    fn qoi_max_input_bytes_limit() {
        use zencodec::decode::{DecodeJob, DecoderConfig};
        use zencodec::encode::{EncodeJob, Encoder, EncoderConfig};

        let pixels = vec![rgb::Rgb::<u8> { r: 0, g: 0, b: 0 }; 4];
        let img = imgref::ImgVec::new(pixels, 2, 2);
        let encoded = QoiEncoderConfig::new()
            .job()
            .encoder()
            .unwrap()
            .encode(view(&img))
            .unwrap();

        let limits = ResourceLimits::none().with_max_input_bytes(5); // too small
        let result = QoiDecoderConfig::new()
            .job()
            .with_limits(limits)
            .decoder(Cow::Borrowed(encoded.data()), &[]);
        assert!(result.is_err());
    }

    #[cfg(feature = "qoi")]
    #[test]
    fn qoi_streaming_decode_rgba() {
        use zencodec::decode::{DecodeJob, DecoderConfig, StreamingDecode};
        use zencodec::encode::{EncodeJob, Encoder, EncoderConfig};

        let pixels = vec![
            rgb::Rgba {
                r: 255u8,
                g: 0,
                b: 0,
                a: 255,
            },
            rgb::Rgba {
                r: 0,
                g: 255,
                b: 0,
                a: 128,
            },
            rgb::Rgba {
                r: 0,
                g: 0,
                b: 255,
                a: 64,
            },
            rgb::Rgba {
                r: 42,
                g: 42,
                b: 42,
                a: 0,
            },
        ];
        let img = imgref::ImgVec::new(pixels, 2, 2);
        let encoded = QoiEncoderConfig::new()
            .job()
            .encoder()
            .unwrap()
            .encode(view(&img))
            .unwrap();

        let mut stream = QoiDecoderConfig::new()
            .job()
            .streaming_decoder(Cow::Borrowed(encoded.data()), &[])
            .unwrap();

        assert!(stream.info().has_alpha);

        // Row 0
        let (y, batch) = stream.next_batch().unwrap().unwrap();
        assert_eq!(y, 0);
        let row0 = batch.to_contiguous_bytes().unwrap();
        assert_eq!(&row0[..], &[255, 0, 0, 255, 0, 255, 0, 128]);

        // Row 1
        let (y, batch) = stream.next_batch().unwrap().unwrap();
        assert_eq!(y, 1);
        let row1 = batch.to_contiguous_bytes().unwrap();
        assert_eq!(&row1[..], &[0, 0, 255, 64, 42, 42, 42, 0]);

        // Done
        assert!(stream.next_batch().unwrap().is_none());
    }

    #[cfg(feature = "qoi")]
    #[test]
    fn qoi_streaming_decode_1x1() {
        use zencodec::decode::{DecodeJob, DecoderConfig, StreamingDecode};
        use zencodec::encode::{EncodeJob, Encoder, EncoderConfig};

        let pixels = vec![rgb::Rgb {
            r: 99u8,
            g: 88,
            b: 77,
        }];
        let img = imgref::ImgVec::new(pixels, 1, 1);
        let encoded = QoiEncoderConfig::new()
            .job()
            .encoder()
            .unwrap()
            .encode(view(&img))
            .unwrap();

        let mut stream = QoiDecoderConfig::new()
            .job()
            .streaming_decoder(Cow::Borrowed(encoded.data()), &[])
            .unwrap();

        let (y, batch) = stream.next_batch().unwrap().unwrap();
        assert_eq!(y, 0);
        assert_eq!(batch.width(), 1);
        assert_eq!(batch.height(), 1);
        assert_eq!(&batch.to_contiguous_bytes().unwrap()[..], &[99, 88, 77]);

        assert!(stream.next_batch().unwrap().is_none());
    }

    #[cfg(feature = "qoi")]
    #[test]
    fn qoi_streaming_encode_rgba_roundtrip() {
        use zencodec::decode::{Decode, DecodeJob, DecoderConfig};
        use zencodec::encode::{EncodeDeclaration, EncodeJob, EncoderConfig, RowEncoder};

        let row0 = vec![
            rgb::Rgba {
                r: 10u8,
                g: 20,
                b: 30,
                a: 255
            };
            3
        ];
        let row1 = vec![
            rgb::Rgba {
                r: 40u8,
                g: 50,
                b: 60,
                a: 128
            };
            3
        ];

        let decl = EncodeDeclaration::new(3, 2, PixelFormat::RGBA8_SRGB);
        let mut encoder = QoiEncoderConfig::new().job().row_encoder(&decl).unwrap();

        let img0 = imgref::ImgVec::new(row0.clone(), 3, 1);
        encoder.push_rows(view(&img0)).unwrap();

        let img1 = imgref::ImgVec::new(row1.clone(), 3, 1);
        encoder.push_rows(view(&img1)).unwrap();

        let output = encoder.finish().unwrap();

        let decoded = QoiDecoderConfig::new()
            .job()
            .decoder(Cow::Borrowed(output.data()), &[])
            .unwrap()
            .decode()
            .unwrap();
        assert!(decoded.has_alpha());
        let buf = decoded.into_buffer();
        let result = buf.as_view().as_imgref::<rgb::Rgba<u8>>().unwrap();
        assert_eq!(result.width(), 3);
        assert_eq!(result.height(), 2);
    }

    #[cfg(feature = "qoi")]
    #[test]
    fn qoi_streaming_encode_width_mismatch_error() {
        use zencodec::encode::{EncodeDeclaration, EncodeJob, EncoderConfig, RowEncoder};

        let decl = EncodeDeclaration::new(3, 2, PixelFormat::RGB8_SRGB);
        let mut encoder = QoiEncoderConfig::new().job().row_encoder(&decl).unwrap();

        let row0 = vec![rgb::Rgb { r: 0u8, g: 0, b: 0 }; 3];
        let img0 = imgref::ImgVec::new(row0, 3, 1);
        encoder.push_rows(view(&img0)).unwrap();

        // Different width — should error
        let row1 = vec![rgb::Rgb { r: 0u8, g: 0, b: 0 }; 5];
        let img1 = imgref::ImgVec::new(row1, 5, 1);
        let result = encoder.push_rows(view(&img1));
        assert!(result.is_err());
    }

    #[cfg(feature = "qoi")]
    #[test]
    fn qoi_streaming_encode_finish_without_push_errors() {
        use zencodec::encode::{EncodeDeclaration, EncodeJob, EncoderConfig, RowEncoder};

        let decl = EncodeDeclaration::new(2, 2, PixelFormat::RGB8_SRGB);
        let encoder = QoiEncoderConfig::new().job().row_encoder(&decl).unwrap();
        let result = encoder.finish();
        assert!(result.is_err());
    }

    #[cfg(feature = "qoi")]
    #[test]
    fn qoi_is_lossless() {
        use zencodec::encode::{EncoderConfig, Fidelity};
        let config = QoiEncoderConfig::new();
        assert_eq!(config.resolved_target_fidelity(), Some(Fidelity::Lossless));
    }

    #[cfg(feature = "qoi")]
    #[test]
    fn qoi_format_is_qoi() {
        use zencodec::decode::DecoderConfig;
        use zencodec::encode::EncoderConfig;
        assert_eq!(QoiEncoderConfig::format(), ImageFormat::Qoi);
        assert_eq!(QoiDecoderConfig::formats(), &[ImageFormat::Qoi]);
    }

    #[cfg(feature = "bmp")]
    #[test]
    fn bmp_capabilities_include_native_gray() {
        let caps = BmpDecoderConfig::capabilities();
        assert!(
            caps.native_gray(),
            "BMP decode capabilities should include native_gray"
        );
        assert!(caps.native_alpha());
        assert!(caps.cheap_probe());
    }

    #[cfg(feature = "bmp")]
    #[test]
    fn bmp_decode_descriptors_include_gray8() {
        let descs = BmpDecoderConfig::supported_pixel_formats();
        assert!(
            descs.contains(&PixelFormat::GRAY8_SRGB),
            "BMP_DECODE_DESCRIPTORS should contain GRAY8_SRGB"
        );
    }

    #[cfg(feature = "bmp")]
    #[test]
    fn bmp_decode_preserves_resolution_and_srgb_descriptor() {
        use zencodec::decode::{Decode, DecodeJob, DecoderConfig};
        #[cfg(feature = "qoi")]
        use zencodec::encode::EncoderConfig;

        let make_bmp = |x_ppm: u32, y_ppm: u32, rgb_bytes: [u8; 6]| -> Vec<u8> {
            let mut buf = Vec::new();
            buf.extend_from_slice(b"BM");
            buf.extend_from_slice(&62u32.to_le_bytes()); // 14 + 40 + 8
            buf.extend_from_slice(&[0u8; 4]);
            buf.extend_from_slice(&54u32.to_le_bytes());
            buf.extend_from_slice(&40u32.to_le_bytes());
            buf.extend_from_slice(&2i32.to_le_bytes()); // width = 2
            buf.extend_from_slice(&1i32.to_le_bytes()); // height = 1
            buf.extend_from_slice(&1u16.to_le_bytes());
            buf.extend_from_slice(&24u16.to_le_bytes());
            buf.extend_from_slice(&0u32.to_le_bytes()); // BI_RGB
            buf.extend_from_slice(&8u32.to_le_bytes());
            buf.extend_from_slice(&x_ppm.to_le_bytes());
            buf.extend_from_slice(&y_ppm.to_le_bytes());
            buf.extend_from_slice(&0u32.to_le_bytes());
            buf.extend_from_slice(&0u32.to_le_bytes());
            // BGR row (2 pixels = 6 bytes + 2 pad)
            buf.extend_from_slice(&[
                rgb_bytes[2],
                rgb_bytes[1],
                rgb_bytes[0],
                rgb_bytes[5],
                rgb_bytes[4],
                rgb_bytes[3],
                0,
                0,
            ]);
            buf
        };

        let expected_pixels = [10u8, 20, 30, 40, 50, 60];
        let bmp = make_bmp(2835, 3780, expected_pixels);
        let probed = BmpDecoderConfig::new().job().probe(&bmp).unwrap();
        let out_info = BmpDecoderConfig::new().job().output_info(&bmp).unwrap();
        let decoded = BmpDecoderConfig::new()
            .job()
            .decoder(Cow::Borrowed(&bmp), &[])
            .unwrap()
            .decode()
            .unwrap();

        assert_eq!(decoded.info(), &probed);
        assert_eq!(
            decoded.info().resolution,
            Some(zencodec::Resolution {
                x: 2835.0,
                y: 3780.0,
                unit: zencodec::ResolutionUnit::Meter,
            })
        );
        assert_eq!(decoded.info().source_color.cicp, Some(zencodec::Cicp::SRGB));
        assert_eq!(decoded.pixel_format(), &PixelFormat::RGB8_SRGB);
        assert_eq!(decoded.pixel_format(), &out_info.native_format);
        assert_eq!(
            decoded.pixels().to_contiguous_bytes().unwrap().as_ref(),
            &expected_pixels
        );
        #[cfg(feature = "qoi")]
        assert!(QoiEncoderConfig::supported_pixel_formats().contains(decoded.pixel_format()));

        // Zero resolution remains None on both probe() and decode().
        let bmp_no_res = make_bmp(0, 0, expected_pixels);
        let probed_no_res = BmpDecoderConfig::new().job().probe(&bmp_no_res).unwrap();
        let decoded_no_res = BmpDecoderConfig::new()
            .job()
            .decoder(Cow::Borrowed(&bmp_no_res), &[])
            .unwrap()
            .decode()
            .unwrap();
        assert_eq!(decoded_no_res.info(), &probed_no_res);
        assert_eq!(decoded_no_res.info().resolution, None);
    }

    #[cfg(feature = "qoi")]
    #[test]
    fn qoi_decode_preserves_cicp_and_transfer_descriptor() {
        use zencodec::decode::{
            Decode, DecodeJob, DecoderConfig, IncrementalDecode, StreamingDecode,
        };
        use zencodec::encode::EncoderConfig;
        use zenpixels::Transfer;

        for (channels, expected_pixels) in [
            (3usize, vec![10u8, 20, 30, 40, 50, 60]),
            (4usize, vec![10u8, 20, 30, 200, 40, 50, 60, 128]),
        ] {
            let layout = if channels == 4 {
                crate::PixelLayout::Rgba8
            } else {
                crate::PixelLayout::Rgb8
            };
            let base_qoi =
                crate::qoi::encode(&expected_pixels, 2, 1, layout, false, &enough::Unstoppable)
                    .unwrap();

            for (colorspace, expected_cicp, expected_tf) in [
                (0u8, zencodec::Cicp::SRGB, Transfer::Srgb),
                (1u8, zencodec::Cicp::new(1, 8, 0, true), Transfer::Linear),
            ] {
                let mut qoi = base_qoi.clone();
                qoi[13] = colorspace;

                let expected_desc = match (channels, colorspace) {
                    (3, 0) => PixelFormat::RGB8_SRGB,
                    (4, 0) => PixelFormat::RGBA8_SRGB,
                    (3, 1) => PixelFormat::RGB8_SRGB
                        .with_transfer(Transfer::Linear)
                        .unwrap(),
                    (4, 1) => PixelFormat::RGBA8_SRGB
                        .with_transfer(Transfer::Linear)
                        .unwrap(),
                    _ => unreachable!(),
                };

                let probed = QoiDecoderConfig::new().job().probe(&qoi).unwrap();
                assert_eq!(probed.source_color.cicp, Some(expected_cicp));
                assert_eq!(probed.transfer_function(), expected_tf);

                let out_info = QoiDecoderConfig::new().job().output_info(&qoi).unwrap();
                assert_eq!(out_info.native_format, expected_desc);

                let decoded = QoiDecoderConfig::new()
                    .job()
                    .decoder(Cow::Borrowed(&qoi), &[])
                    .unwrap()
                    .decode()
                    .unwrap();
                assert_eq!(decoded.info(), &probed);
                assert_eq!(decoded.pixel_format(), &expected_desc);
                assert_eq!(decoded.pixel_format().color().transfer(), Some(expected_tf));
                assert_eq!(
                    decoded.pixels().to_contiguous_bytes().unwrap().as_ref(),
                    &expected_pixels
                );
                if colorspace == 0 {
                    assert!(
                        QoiEncoderConfig::supported_pixel_formats()
                            .contains(decoded.pixel_format())
                    );
                }

                // Streaming decode matches probe() and descriptor.
                let mut stream = QoiDecoderConfig::new()
                    .job()
                    .streaming_decoder(Cow::Borrowed(&qoi), &[])
                    .unwrap();
                assert_eq!(stream.info(), &probed);
                let (y, batch) = stream.next_batch().unwrap().unwrap();
                assert_eq!(y, 0);
                assert_eq!(batch.format(), &expected_desc);
                assert_eq!(
                    batch.to_contiguous_bytes().unwrap().as_ref(),
                    &expected_pixels
                );
                assert!(stream.next_batch().unwrap().is_none());

                // Incremental decode matches probe() and descriptor.
                let mut inc = QoiDecoderConfig::new()
                    .job()
                    .into_incremental_decoder(&[])
                    .unwrap();
                let mut sink = zencodec_io::CollectSink::new();
                zencodec_io::drive_from_slice(&mut inc, &qoi, &mut sink, None, qoi.len()).unwrap();
                assert_eq!(inc.info(), Some(&probed));
                assert_eq!(inc.output_pixel_format(), Some(expected_desc.clone()));
                assert_eq!(sink.pixel_format(), Some(expected_desc));
                assert_eq!(sink.bytes(), &expected_pixels);
            }
        }
    }

    // ── HDR zencodec trait tests ───────────────────────────────────────

    #[cfg(feature = "hdr")]
    #[test]
    fn hdr_encode_decode_f32_roundtrip() {
        use zencodec::decode::{Decode, DecodeJob, DecoderConfig};
        use zencodec::encode::{EncodeJob, Encoder, EncoderConfig};

        let pixels = vec![
            rgb::Rgb {
                r: 1.0f32,
                g: 0.5,
                b: 0.25,
            },
            rgb::Rgb {
                r: 0.0,
                g: 0.0,
                b: 0.0,
            },
            rgb::Rgb {
                r: 2.0,
                g: 1.5,
                b: 0.75,
            },
            rgb::Rgb {
                r: 0.1,
                g: 0.2,
                b: 0.3,
            },
        ];
        let img = imgref::ImgVec::new(pixels.clone(), 2, 2);
        let encoded = HdrEncoderConfig::new()
            .with_sample_policy(crate::HdrSamplePolicy::Quantize)
            .job()
            .encoder()
            .unwrap()
            .encode(view(&img))
            .unwrap();
        assert_eq!(encoded.format(), ImageFormat::Hdr);

        let decoded = HdrDecoderConfig::new()
            .job()
            .decoder(Cow::Borrowed(encoded.data()), &[])
            .unwrap()
            .decode()
            .unwrap();
        assert_eq!(decoded.width(), 2);
        assert_eq!(decoded.height(), 2);

        assert!(!decoded.has_alpha());
        let buf = decoded.into_buffer();
        let rgb_img = buf.as_view().as_imgref::<rgb::Rgb<f32>>().unwrap();
        let result = rgb_img.buf();

        // RGBE is lossy — verify within epsilon
        let eps = 0.02;
        for (i, orig) in pixels.iter().enumerate() {
            let got = &result[i];
            assert!(
                (got.r - orig.r).abs() < eps,
                "pixel {i} r: expected {}, got {}",
                orig.r,
                got.r
            );
            assert!(
                (got.g - orig.g).abs() < eps,
                "pixel {i} g: expected {}, got {}",
                orig.g,
                got.g
            );
            assert!(
                (got.b - orig.b).abs() < eps,
                "pixel {i} b: expected {}, got {}",
                orig.b,
                got.b
            );
        }
    }

    #[cfg(feature = "hdr")]
    #[test]
    fn hdr_probe_extracts_info() {
        use zencodec::decode::{DecodeJob, DecoderConfig};
        use zencodec::encode::{EncodeJob, Encoder, EncoderConfig};

        let pixels = vec![
            rgb::Rgb {
                r: 1.0f32,
                g: 0.5,
                b: 0.25,
            };
            6
        ];
        let img = imgref::ImgVec::new(pixels, 3, 2);
        let encoded = HdrEncoderConfig::new()
            .with_sample_policy(crate::HdrSamplePolicy::Quantize)
            .job()
            .encoder()
            .unwrap()
            .encode(view(&img))
            .unwrap();

        let info = HdrDecoderConfig::new().job().probe(encoded.data()).unwrap();
        assert_eq!(info.width, 3);
        assert_eq!(info.height, 2);
        assert_eq!(info.format, ImageFormat::Hdr);
        assert!(!info.has_alpha);
        assert_eq!(info.source_color.bit_depth, Some(32));
        assert_eq!(info.source_color.channel_count, Some(3));
        // Linear CICP: color_primaries=1, transfer_characteristics=8, matrix_coefficients=0, full_range=true
        let cicp = info.source_color.cicp.unwrap();
        assert_eq!(cicp.color_primaries, 1);
        assert_eq!(cicp.transfer_characteristics, 8);
        assert_eq!(cicp.matrix_coefficients, 0);
        assert!(cicp.full_range);
    }

    #[cfg(feature = "hdr")]
    #[test]
    fn hdr_streaming_decode() {
        use zencodec::decode::{DecodeJob, DecoderConfig, StreamingDecode};
        use zencodec::encode::{EncodeJob, Encoder, EncoderConfig};

        let pixels = vec![
            rgb::Rgb {
                r: 1.0f32,
                g: 0.5,
                b: 0.25,
            },
            rgb::Rgb {
                r: 0.5,
                g: 1.0,
                b: 0.75,
            },
            rgb::Rgb {
                r: 0.1,
                g: 0.2,
                b: 0.3,
            },
            rgb::Rgb {
                r: 2.0,
                g: 1.5,
                b: 1.0,
            },
        ];
        let img = imgref::ImgVec::new(pixels.clone(), 2, 2);
        let encoded = HdrEncoderConfig::new()
            .with_sample_policy(crate::HdrSamplePolicy::Quantize)
            .job()
            .encoder()
            .unwrap()
            .encode(view(&img))
            .unwrap();

        let mut stream = HdrDecoderConfig::new()
            .job()
            .streaming_decoder(Cow::Borrowed(encoded.data()), &[])
            .unwrap();

        assert_eq!(stream.info().width, 2);
        assert_eq!(stream.info().height, 2);
        assert!(!stream.info().has_alpha);

        let eps = 0.02;

        // Row 0
        let (y, batch) = stream.next_batch().unwrap().unwrap();
        assert_eq!(y, 0);
        assert_eq!(batch.height(), 1);
        assert_eq!(batch.width(), 2);
        let row0_bytes = batch.to_contiguous_bytes().unwrap();
        // 2 pixels * 3 floats * 4 bytes = 24 bytes
        assert_eq!(row0_bytes.len(), 24);
        let r0 = f32::from_le_bytes([row0_bytes[0], row0_bytes[1], row0_bytes[2], row0_bytes[3]]);
        assert!((r0 - 1.0).abs() < eps, "row0 px0 r = {r0}");

        // Row 1
        let (y, batch) = stream.next_batch().unwrap().unwrap();
        assert_eq!(y, 1);
        assert_eq!(batch.height(), 1);

        // Done
        assert!(stream.next_batch().unwrap().is_none());
    }

    #[cfg(feature = "hdr")]
    #[test]
    fn hdr_streaming_encode_roundtrip() {
        use zencodec::decode::{Decode, DecodeJob, DecoderConfig};
        use zencodec::encode::{EncodeDeclaration, EncodeJob, EncoderConfig, RowEncoder};

        let row0: Vec<rgb::Rgb<f32>> = vec![
            rgb::Rgb {
                r: 1.0f32,
                g: 0.5,
                b: 0.25,
            },
            rgb::Rgb {
                r: 0.3,
                g: 0.6,
                b: 0.9,
            },
        ];
        let row1: Vec<rgb::Rgb<f32>> = vec![
            rgb::Rgb {
                r: 2.0f32,
                g: 1.5,
                b: 1.0,
            },
            rgb::Rgb {
                r: 0.1,
                g: 0.2,
                b: 0.3,
            },
        ];

        let decl = EncodeDeclaration::new(2, 2, PixelFormat::RGBF32_LINEAR);
        let mut encoder = HdrEncoderConfig::new()
            .with_sample_policy(crate::HdrSamplePolicy::Quantize)
            .job()
            .row_encoder(&decl)
            .unwrap();

        let img0 = imgref::ImgVec::new(row0.clone(), 2, 1);
        encoder.push_rows(view(&img0)).unwrap();

        let img1 = imgref::ImgVec::new(row1.clone(), 2, 1);
        encoder.push_rows(view(&img1)).unwrap();

        let output = encoder.finish().unwrap();
        assert_eq!(output.format(), ImageFormat::Hdr);

        // Decode and verify
        let decoded = HdrDecoderConfig::new()
            .job()
            .decoder(Cow::Borrowed(output.data()), &[])
            .unwrap()
            .decode()
            .unwrap();
        assert_eq!(decoded.width(), 2);
        assert_eq!(decoded.height(), 2);

        let buf = decoded.into_buffer();
        let rgb_img = buf.as_view().as_imgref::<rgb::Rgb<f32>>().unwrap();
        let result = rgb_img.buf();
        let all_pixels: Vec<rgb::Rgb<f32>> = row0.into_iter().chain(row1).collect();

        let eps = 0.02;
        for (i, orig) in all_pixels.iter().enumerate() {
            let got = &result[i];
            assert!(
                (got.r - orig.r).abs() < eps,
                "pixel {i} r mismatch: {:.3} vs {:.3}",
                got.r,
                orig.r,
            );
            assert!((got.g - orig.g).abs() < eps, "pixel {i} g mismatch",);
            assert!((got.b - orig.b).abs() < eps, "pixel {i} b mismatch",);
        }
    }

    #[cfg(feature = "hdr")]
    #[test]
    fn hdr_capabilities_correct() {
        use zencodec::decode::DecoderConfig;
        use zencodec::encode::EncoderConfig;

        let enc_caps = HdrEncoderConfig::capabilities();
        assert!(enc_caps.hdr());
        assert!(enc_caps.native_f32());
        assert!(enc_caps.stop());
        assert!(!enc_caps.lossless());
        assert!(!enc_caps.native_alpha());
        assert!(!enc_caps.native_gray());
        assert!(!enc_caps.icc());

        let dec_caps = HdrDecoderConfig::capabilities();
        assert!(dec_caps.hdr());
        assert!(dec_caps.native_f32());
        assert!(dec_caps.cheap_probe());
        assert!(dec_caps.streaming());
        assert!(dec_caps.stop());
        assert!(!dec_caps.native_alpha());
        assert!(!dec_caps.native_gray());
    }

    #[cfg(feature = "hdr")]
    #[test]
    fn hdr_format_is_hdr() {
        use zencodec::decode::DecoderConfig;
        use zencodec::encode::EncoderConfig;
        assert_eq!(HdrEncoderConfig::format(), ImageFormat::Hdr);
        assert_eq!(HdrDecoderConfig::formats(), &[ImageFormat::Hdr]);
    }

    #[cfg(feature = "hdr")]
    #[test]
    fn hdr_animation_rejected() {
        use zencodec::decode::{DecodeJob, DecoderConfig};
        use zencodec::encode::{EncodeJob, EncoderConfig};

        // Animation encode
        let result = HdrEncoderConfig::new()
            .with_sample_policy(crate::HdrSamplePolicy::Quantize)
            .job()
            .animation_frame_encoder();
        assert!(result.is_err());

        // Animation decode
        let pixels = vec![
            rgb::Rgb {
                r: 1.0f32,
                g: 0.5,
                b: 0.25,
            };
            1
        ];
        let img = imgref::ImgVec::new(pixels, 1, 1);
        let encoded = HdrEncoderConfig::new()
            .with_sample_policy(crate::HdrSamplePolicy::Quantize)
            .job()
            .encoder()
            .unwrap()
            .encode(view(&img))
            .unwrap();
        let result = HdrDecoderConfig::new()
            .job()
            .animation_frame_decoder(Cow::Borrowed(encoded.data()), &[]);
        assert!(result.is_err());
    }

    // ── TGA zencodec trait tests ──────────────────────────────────────

    #[cfg(feature = "tga")]
    #[test]
    fn tga_encode_decode_rgb8_roundtrip() {
        use zencodec::decode::{Decode, DecodeJob, DecoderConfig};
        use zencodec::encode::{EncodeJob, Encoder, EncoderConfig};

        let pixels = vec![
            rgb::Rgb {
                r: 255u8,
                g: 0,
                b: 0,
            },
            rgb::Rgb { r: 0, g: 255, b: 0 },
            rgb::Rgb { r: 0, g: 0, b: 255 },
            rgb::Rgb {
                r: 42,
                g: 42,
                b: 42,
            },
        ];
        let img = imgref::ImgVec::new(pixels.clone(), 2, 2);
        let encoded = TgaEncoderConfig::new()
            .job()
            .encoder()
            .unwrap()
            .encode(view(&img))
            .unwrap();

        let decoded = TgaDecoderConfig::new()
            .job()
            .decoder(Cow::Borrowed(encoded.data()), &[])
            .unwrap()
            .decode()
            .unwrap();
        let buf = decoded.into_buffer();
        let rgb_img = buf.as_view().as_imgref::<rgb::Rgb<u8>>().unwrap();
        assert_eq!(rgb_img.buf(), &pixels);
    }

    #[cfg(feature = "tga")]
    #[test]
    fn tga_encode_decode_gray8_roundtrip() {
        use zencodec::decode::{Decode, DecodeJob, DecoderConfig};
        use zencodec::encode::{EncodeJob, Encoder, EncoderConfig};

        let pixels = vec![
            rgb::Gray::new(0u8),
            rgb::Gray::new(128),
            rgb::Gray::new(255),
            rgb::Gray::new(64),
        ];
        let img = imgref::ImgVec::new(pixels.clone(), 2, 2);
        let encoded = TgaEncoderConfig::new()
            .job()
            .encoder()
            .unwrap()
            .encode(view(&img))
            .unwrap();

        let decoded = TgaDecoderConfig::new()
            .job()
            .decoder(Cow::Borrowed(encoded.data()), &[])
            .unwrap()
            .decode()
            .unwrap();
        let buf = decoded.into_buffer();
        let gray_img = buf.as_view().as_imgref::<rgb::Gray<u8>>().unwrap();
        assert_eq!(gray_img.buf(), &pixels);
    }

    #[cfg(feature = "tga")]
    #[test]
    fn tga_probe_extracts_info() {
        use zencodec::decode::{DecodeJob, DecoderConfig};
        use zencodec::encode::{EncodeJob, Encoder, EncoderConfig};

        let pixels = vec![
            rgb::Rgba::<u8> {
                r: 1,
                g: 2,
                b: 3,
                a: 4
            };
            4
        ];
        let img = imgref::ImgVec::new(pixels, 2, 2);
        let encoded = TgaEncoderConfig::new()
            .job()
            .encoder()
            .unwrap()
            .encode(view(&img))
            .unwrap();

        let info = TgaDecoderConfig::new().job().probe(encoded.data()).unwrap();
        assert_eq!(info.width, 2);
        assert_eq!(info.height, 2);
        assert!(info.has_alpha);
        assert_eq!(info.source_color.bit_depth, Some(32));
    }

    #[cfg(feature = "tga")]
    #[test]
    fn tga_streaming_decode() {
        use zencodec::decode::{DecodeJob, DecoderConfig, StreamingDecode};
        use zencodec::encode::{EncodeJob, Encoder, EncoderConfig};

        let pixels = vec![
            rgb::Rgb {
                r: 10u8,
                g: 20,
                b: 30,
            },
            rgb::Rgb {
                r: 40,
                g: 50,
                b: 60,
            },
            rgb::Rgb {
                r: 70,
                g: 80,
                b: 90,
            },
            rgb::Rgb {
                r: 100,
                g: 110,
                b: 120,
            },
        ];
        let img = imgref::ImgVec::new(pixels, 2, 2);
        let encoded = TgaEncoderConfig::new()
            .job()
            .encoder()
            .unwrap()
            .encode(view(&img))
            .unwrap();

        let mut stream = TgaDecoderConfig::new()
            .job()
            .streaming_decoder(Cow::Borrowed(encoded.data()), &[])
            .unwrap();

        assert_eq!(stream.info().width, 2);
        assert_eq!(stream.info().height, 2);

        let (y, batch) = stream.next_batch().unwrap().unwrap();
        assert_eq!(y, 0);
        assert_eq!(
            &batch.to_contiguous_bytes().unwrap()[..],
            &[10, 20, 30, 40, 50, 60]
        );

        let (y, _) = stream.next_batch().unwrap().unwrap();
        assert_eq!(y, 1);

        assert!(stream.next_batch().unwrap().is_none());
    }

    #[cfg(feature = "tga")]
    #[test]
    fn tga_streaming_encode_roundtrip() {
        use zencodec::decode::{Decode, DecodeJob, DecoderConfig};
        use zencodec::encode::{EncodeDeclaration, EncodeJob, EncoderConfig, RowEncoder};

        let decl = EncodeDeclaration::new(2, 2, PixelFormat::RGB8_SRGB);
        let mut encoder = TgaEncoderConfig::new().job().row_encoder(&decl).unwrap();

        let row0 = vec![
            rgb::Rgb { r: 1u8, g: 2, b: 3 },
            rgb::Rgb { r: 4, g: 5, b: 6 },
        ];
        let img0 = imgref::ImgVec::new(row0, 2, 1);
        encoder.push_rows(view(&img0)).unwrap();

        let row1 = vec![
            rgb::Rgb { r: 7u8, g: 8, b: 9 },
            rgb::Rgb {
                r: 10,
                g: 11,
                b: 12,
            },
        ];
        let img1 = imgref::ImgVec::new(row1, 2, 1);
        encoder.push_rows(view(&img1)).unwrap();

        let output = encoder.finish().unwrap();

        let decoded = TgaDecoderConfig::new()
            .job()
            .decoder(Cow::Borrowed(output.data()), &[])
            .unwrap()
            .decode()
            .unwrap();
        let buf = decoded.into_buffer();
        let result = buf.as_view().as_imgref::<rgb::Rgb<u8>>().unwrap();
        assert_eq!(result.width(), 2);
        assert_eq!(result.height(), 2);
    }

    #[cfg(feature = "tga")]
    #[test]
    fn tga_capabilities_correct() {
        use zencodec::decode::DecoderConfig;
        use zencodec::encode::EncoderConfig;

        let enc_caps = TgaEncoderConfig::capabilities();
        assert!(enc_caps.lossless());
        assert!(enc_caps.native_alpha());
        assert!(enc_caps.native_gray());
        assert!(enc_caps.stop());

        let dec_caps = TgaDecoderConfig::capabilities();
        assert!(dec_caps.cheap_probe());
        assert!(dec_caps.native_alpha());
        assert!(dec_caps.native_gray());
        assert!(dec_caps.streaming());
    }

    #[cfg(feature = "tga")]
    #[test]
    fn tga_animation_rejected() {
        use zencodec::decode::{DecodeJob, DecoderConfig};
        use zencodec::encode::{EncodeJob, EncoderConfig};

        assert!(
            TgaEncoderConfig::new()
                .job()
                .animation_frame_encoder()
                .is_err()
        );

        let pixels = vec![rgb::Rgb { r: 0u8, g: 0, b: 0 }; 1];
        let img = imgref::ImgVec::new(pixels, 1, 1);
        let encoded = TgaEncoderConfig::new()
            .job()
            .encoder()
            .unwrap()
            .encode(view(&img))
            .unwrap();
        let result = TgaDecoderConfig::new()
            .job()
            .animation_frame_decoder(Cow::Borrowed(encoded.data()), &[]);
        assert!(result.is_err());
    }
}

#[cfg(all(
    test,
    any(
        feature = "convert",
        all(
            feature = "pnm",
            feature = "bmp",
            feature = "farbfeld",
            feature = "qoi",
            feature = "tga",
            feature = "hdr"
        )
    )
))]
mod bitmap_negotiate_tests {
    use super::*;
    #[cfg(feature = "convert")]
    use alloc::vec;
    #[cfg(feature = "convert")]
    use zencodec::decode::DecodeOutput;
    use zenpixels::PixelFormat;
    #[cfg(feature = "convert")]
    use zenpixels::{AlphaMode, PixelBuf, SampleLayout};

    #[cfg(feature = "convert")]
    #[test]
    fn bitmap_negotiation_preserves_farbfeld_16bit_and_hdr_f32_and_expands_rgb8() {
        // 1. RGB8 -> RGBA8 / BGRA8 expansion succeeds with Opaque alpha.
        let rgb = PixelBuf::from_bytes(vec![10, 20, 30], 1, 1, PixelFormat::RGB8_SRGB).unwrap();
        let info = ImageInfo::new(1, 1, ImageFormat::Pnm);
        let out = negotiate_bitmap_output(
            DecodeOutput::new(rgb, info),
            &[PixelFormat::BGRA8_SRGB],
            None,
            &enough::Unstoppable,
        )
        .unwrap();
        assert_eq!(out.pixels().format().layout(), SampleLayout::BGRA8);
        assert_eq!(out.pixels().format().color().alpha(), AlphaMode::Opaque);
        assert_eq!(out.pixels().row(0), &[30, 20, 10, 255]);

        // 2. Farbfeld 16-bit RGBA with [RGBA8, RGBA16] keeps 16-bit.
        let ff = PixelBuf::from_typed(
            vec![1000u16, 2000, 3000, 65535],
            1,
            1,
            PixelFormat::RGBA16_SRGB,
        )
        .unwrap();
        let info_ff = ImageInfo::new(1, 1, ImageFormat::Farbfeld);
        let out_ff = negotiate_bitmap_output(
            DecodeOutput::new(ff, info_ff),
            &[PixelFormat::RGBA8_SRGB, PixelFormat::RGBA16_SRGB],
            None,
            &enough::Unstoppable,
        )
        .unwrap();
        assert_eq!(out_ff.pixels().format().layout(), SampleLayout::RGBA16);

        // 3. Radiance HDR F32 with [RGB8_SRGB] refuses unanchored float HDR -> 8-bit SDR flattening.
        let hdr = PixelBuf::from_typed(vec![2.5f32, 1.0, 0.25], 1, 1, PixelFormat::RGBF32_LINEAR)
            .unwrap();
        let info_hdr = ImageInfo::new(1, 1, ImageFormat::Hdr);
        let out_hdr = negotiate_bitmap_output(
            DecodeOutput::new(hdr, info_hdr),
            &[PixelFormat::RGB8_SRGB],
            None,
            &enough::Unstoppable,
        )
        .unwrap();
        assert_eq!(out_hdr.pixels().format().layout(), SampleLayout::RGBF32);
    }

    #[cfg(all(
        feature = "pnm",
        feature = "bmp",
        feature = "farbfeld",
        feature = "qoi",
        feature = "tga",
        feature = "hdr"
    ))]
    #[test]
    fn bitmap_resource_estimate_bounds_match_format_working_sets() {
        use zencodec::decode::DecoderConfig as _;
        use zencodec::encode::EncoderConfig as _;
        use zencodec::estimate::{ComputeEnvironment, ImageCharacteristics};

        let image = ImageCharacteristics::new(1024, 768, PixelFormat::RGBA8_SRGB);
        let env = ComputeEnvironment::conservative();
        let px = image.pixels();
        let w = u64::from(image.width());
        let h = u64::from(image.height());
        let input = image.uncompressed_frame_bytes();
        let runtime = BITMAP_ENCODE_RUNTIME_ALLOWANCE;

        // Encode bounds: input + 2 * staging + 6 * file + 1 MiB runtime allowance.
        let pnm_enc = PnmEncoderConfig::new().estimate_encode_resources(&image, &env);
        assert_eq!(
            pnm_enc.peak_memory_bytes_max().unwrap(),
            input + (px * 12) * 2 + (px * 12 + 128) * 6 + runtime
        );

        let bmp_enc = BmpEncoderConfig::new().estimate_encode_resources(&image, &env);
        let bmp_file = px * 4 + h * 3 + 14 + 40 + 256 * 4;
        assert_eq!(
            bmp_enc.peak_memory_bytes_max().unwrap(),
            input + (px * 4) * 2 + bmp_file * 6 + runtime
        );

        let ff_enc = FarbfeldEncoderConfig::new().estimate_encode_resources(&image, &env);
        assert_eq!(
            ff_enc.peak_memory_bytes_max().unwrap(),
            input + (px * 8) * 2 + (px * 8 + 16) * 6 + runtime
        );

        let qoi_enc = QoiEncoderConfig::new().estimate_encode_resources(&image, &env);
        let qoi_file = (px * 5 + 14 + 8).max(14 + 64 * 1024);
        assert_eq!(
            qoi_enc.peak_memory_bytes_max().unwrap(),
            input + (px * 4) * 2 + qoi_file * 6 + runtime
        );

        let tga_enc = TgaEncoderConfig::new().estimate_encode_resources(&image, &env);
        assert_eq!(
            tga_enc.peak_memory_bytes_max().unwrap(),
            input + (px * 4) * 2 + (px * 4 + 18) * 6 + runtime
        );

        let hdr_enc = HdrEncoderConfig::new().estimate_encode_resources(&image, &env);
        let hdr_file = px * 8 + h * 4 + 64;
        let hdr_staging = px * 12 + w * 4;
        assert_eq!(
            hdr_enc.peak_memory_bytes_max().unwrap(),
            input + hdr_staging * 2 + hdr_file * 6 + runtime
        );

        // Decode bounds: trivial_max + 2 * native_pixel_bytes * px + scratch.
        let base_dec = trivial_decode_resources(&image, &env)
            .peak_memory_bytes_max()
            .unwrap();
        assert_eq!(
            PnmDecoderConfig::new()
                .estimate_decode_resources(&image, &env)
                .peak_memory_bytes_max()
                .unwrap(),
            base_dec + px * 16 * 2 + w * 16
        );
        assert_eq!(
            BmpDecoderConfig::new()
                .estimate_decode_resources(&image, &env)
                .peak_memory_bytes_max()
                .unwrap(),
            base_dec + px * 8 * 2
        );
        assert_eq!(
            FarbfeldDecoderConfig::new()
                .estimate_decode_resources(&image, &env)
                .peak_memory_bytes_max()
                .unwrap(),
            base_dec + px * 8 * 2 + w * 8
        );
        assert_eq!(
            QoiDecoderConfig::new()
                .estimate_decode_resources(&image, &env)
                .peak_memory_bytes_max()
                .unwrap(),
            base_dec + px * 4 * 2 + w * 4
        );
        assert_eq!(
            TgaDecoderConfig::new()
                .estimate_decode_resources(&image, &env)
                .peak_memory_bytes_max()
                .unwrap(),
            base_dec + px * 4 * 2 + u64::from(u16::MAX) * 4 + w * 4
        );
        assert_eq!(
            HdrDecoderConfig::new()
                .estimate_decode_resources(&image, &env)
                .peak_memory_bytes_max()
                .unwrap(),
            base_dec + px * 16 * 2 + w * 16
        );
    }
}
