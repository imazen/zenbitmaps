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
pub(crate) fn decode_png(
    payload: &[u8],
    expected: (u32, u32),
    limits: Option<&Limits>,
    stop: &dyn Stop,
) -> Result<PixelBuf> {
    stop_check(stop)?;
    dimensions_match(expected, png_dimensions(payload)?, limits)?;
    let config = zenpng::PngDecodeConfig::strict()
        .with_max_memory(max_memory(limits))
        .with_max_pixels(max_pixels(limits))
        .with_max_threads(1);
    let decoded = zenpng::decode(payload, &config, stop).map_err(|error| match error.error() {
        zenpng::PngError::Stopped(reason) => at!(BitmapError::from(*reason)),
        zenpng::PngError::LimitExceeded(limit) => {
            at!(BitmapError::LimitExceeded(alloc::format!("{limit}")))
        }
        zenpng::PngError::Truncated(_) => at!(BitmapError::UnexpectedEof),
        _ => bad_data(error),
    })?;
    Ok(decoded.pixels)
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
