use alloc::fmt::Display;
use alloc::vec::Vec;
#[cfg(any(feature = "ico", feature = "dib-png"))]
use zenpixels::PixelBuf;

use crate::limits::{DEFAULT_MAX_MEMORY_BYTES, DEFAULT_MAX_PIXELS, check_dimensions};
use crate::{BitmapError, Limits, Result, Stop};
use whereat::{At, at};

pub(crate) fn bad_header(message: &'static str) -> At<BitmapError> {
    at!(BitmapError::InvalidHeader(message.into()))
}

pub(crate) fn bad_data(error: impl Display) -> At<BitmapError> {
    at!(BitmapError::InvalidData(alloc::format!("{error}")))
}

pub(crate) fn append(output: &mut Vec<u8>, bytes: &[u8]) -> Result<()> {
    output
        .try_reserve(bytes.len())
        .map_err(|_| at!(BitmapError::OutOfMemory("bitmap container buffer".into())))?;
    output.extend_from_slice(bytes);
    Ok(())
}

pub(crate) fn stop_check(stop: &dyn Stop) -> Result<()> {
    stop.check()
        .map_err(|reason| at!(BitmapError::from(reason)))
}

pub(crate) fn dimensions_match(
    expected: (u32, u32),
    actual: (u32, u32),
    limits: Option<&Limits>,
) -> Result<()> {
    if actual != expected || actual.0 == 0 || actual.1 == 0 {
        return Err(bad_header(
            "embedded image dimensions disagree with the container",
        ));
    }
    check_dimensions(actual.0, actual.1, limits)
}

pub(crate) fn max_memory(limits: Option<&Limits>) -> u64 {
    limits
        .and_then(|limits| limits.max_memory_bytes)
        .unwrap_or(DEFAULT_MAX_MEMORY_BYTES)
}

pub(crate) fn max_pixels(limits: Option<&Limits>) -> u64 {
    limits
        .and_then(|limits| limits.max_pixels)
        .unwrap_or(DEFAULT_MAX_PIXELS)
}

#[cfg(any(feature = "ico", feature = "dib-png"))]
pub(crate) fn png_dimensions(payload: &[u8]) -> Result<(u32, u32)> {
    // The fixed IHDR is enough to reject a dimension mismatch before the
    // decoder examines metadata and compressed chunks.
    let header = payload
        .get(..33)
        .ok_or_else(|| at!(BitmapError::UnexpectedEof))?;
    if !header.starts_with(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR") {
        return Err(bad_header("expected PNG signature and IHDR"));
    }
    let width = u32::from_be_bytes([header[16], header[17], header[18], header[19]]);
    let height = u32::from_be_bytes([header[20], header[21], header[22], header[23]]);
    Ok((width, height))
}

#[cfg(any(feature = "ico", feature = "dib-png"))]
pub(crate) struct ProbedPng {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) pixel_format: zenpixels::PixelFormat,
    pub(crate) bit_depth: u8,
    pub(crate) has_alpha: bool,
}

#[cfg(any(feature = "ico", feature = "dib-png"))]
fn map_zencodec_png_err(error: At<zencodec::CodecError>) -> At<BitmapError> {
    use zencodec::errors::{ImageError, ResourceError};
    match error.error().category() {
        zencodec::ErrorCategory::Stopped(reason) => at!(BitmapError::from(reason)),
        zencodec::ErrorCategory::Resource(ResourceError::Limits(_)) => {
            at!(BitmapError::LimitExceeded(alloc::format!("{error}")))
        }
        zencodec::ErrorCategory::Resource(ResourceError::OutOfMemory) => {
            at!(BitmapError::OutOfMemory(alloc::format!("{error}")))
        }
        zencodec::ErrorCategory::Image(ImageError::UnexpectedEof) => {
            at!(BitmapError::UnexpectedEof)
        }
        _ => bad_data(error),
    }
}

#[cfg(any(feature = "ico", feature = "dib-png"))]
pub(crate) fn probe_png(
    payload: &[u8],
    expected: (u32, u32),
    limits: Option<&Limits>,
    stop: &dyn Stop,
) -> Result<ProbedPng> {
    use zencodec::decode::{DecodeJob as _, DecoderConfig as _};

    stop_check(stop)?;
    let dims = png_dimensions(payload)?;
    if dims != expected || dims.0 == 0 || dims.1 == 0 {
        return Err(bad_header(
            "embedded image dimensions disagree with the container",
        ));
    }
    let job = zenpng::PngDecoderConfig::new().job();
    let info = job.probe(payload).map_err(map_zencodec_png_err)?;
    if (info.width, info.height) != expected {
        return Err(bad_header(
            "embedded image dimensions disagree with the container",
        ));
    }
    if let Some(icc) = &info.source_color.icc_profile {
        crate::limits::check_output_size(icc.len(), limits)?;
    }
    let out = job.output_info(payload).map_err(map_zencodec_png_err)?;

    Ok(ProbedPng {
        width: info.width,
        height: info.height,
        pixel_format: out.native_format,
        bit_depth: info.source_color.bit_depth.unwrap_or(payload[24]),
        has_alpha: info.has_alpha,
    })
}

#[cfg(any(feature = "ico", feature = "dib-png"))]
pub(crate) fn decode_png(
    payload: &[u8],
    expected: (u32, u32),
    limits: Option<&Limits>,
    stop: &dyn Stop,
) -> Result<PixelBuf> {
    use zencodec::decode::{Decode as _, DecodeJob as _, DecoderConfig as _};

    stop_check(stop)?;
    dimensions_match(expected, png_dimensions(payload)?, limits)?;
    let zc_limits = zencodec::ResourceLimits::none()
        .with_max_memory(max_memory(limits))
        .with_max_pixels(max_pixels(limits))
        .with_threading(zencodec::ThreadingPolicy::Sequential);
    let decoded = zenpng::PngDecoderConfig::new()
        .job()
        .with_limits(zc_limits)
        .decoder(alloc::borrow::Cow::Borrowed(payload), &[])
        .map_err(map_zencodec_png_err)?
        .decode()
        .map_err(map_zencodec_png_err)?;
    stop_check(stop)?;
    Ok(decoded.into_buffer())
}

pub(crate) fn le16(bytes: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes([bytes[offset], bytes[offset + 1]])
}

pub(crate) fn le32(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(
        bytes[offset..offset + 4]
            .try_into()
            .expect("field has four bytes"),
    )
}
