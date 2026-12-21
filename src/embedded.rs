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
pub(crate) fn probe_png(
    payload: &[u8],
    expected: (u32, u32),
    limits: Option<&Limits>,
    stop: &dyn Stop,
) -> Result<ProbedPng> {
    use zenpixels::{
        ColorSpace, CustomPrimaries, Gamma, IccColorSpace, PixelFormat, Primaries, RenderingIntent,
        SampleLayout, SignalRange, Transfer,
    };

    stop_check(stop)?;
    let dims = png_dimensions(payload)?;
    if dims != expected || dims.0 == 0 || dims.1 == 0 {
        return Err(bad_header(
            "embedded image dimensions disagree with the container",
        ));
    }
    let info = zenpng::probe(payload).map_err(|error| match error.error() {
        zenpng::PngError::Stopped(reason) => at!(BitmapError::from(*reason)),
        zenpng::PngError::LimitExceeded(limit) => {
            at!(BitmapError::LimitExceeded(alloc::format!("{limit}")))
        }
        zenpng::PngError::Truncated(_) => at!(BitmapError::UnexpectedEof),
        _ => bad_data(error),
    })?;
    if (info.width, info.height) != expected {
        return Err(bad_header(
            "embedded image dimensions disagree with the container",
        ));
    }
    if let Some(icc) = &info.icc_profile {
        crate::limits::check_output_size(icc.len(), limits)?;
    }

    let intrinsic_alpha = info.color_type == 4 || info.color_type == 6;
    let has_trns = info.has_alpha && !intrinsic_alpha;
    let mut spec = match (info.color_type, info.bit_depth, has_trns) {
        (0, 16, false) => PixelFormat::GRAY16_SRGB,
        (0, 16, true) => crate::pixel::PixelLayout::GRAYA16_SRGB,
        (0, _, false) => PixelFormat::GRAY8_SRGB,
        (0, _, true) => PixelFormat::RGBA8_SRGB,
        (2, 16, false) => PixelFormat::RGB16_SRGB,
        (2, 16, true) => PixelFormat::RGBA16_SRGB,
        (2, 8, false) => PixelFormat::RGB8_SRGB,
        (2, 8, true) => PixelFormat::RGBA8_SRGB,
        (3, _, true) => PixelFormat::RGBA8_SRGB,
        (3, _, false) => PixelFormat::RGB8_SRGB,
        (4, 16, _) => crate::pixel::PixelLayout::GRAYA16_SRGB,
        (4, 8, _) => PixelFormat::RGBA8_SRGB,
        (6, 16, _) => PixelFormat::RGBA16_SRGB,
        _ => PixelFormat::RGBA8_SRGB,
    };

    let layout = spec.layout();
    let gray = layout.order().is_gray_family();
    let alpha = spec.color().alpha();

    if let Some(cicp) = info.cicp.filter(|c| c.matrix_coefficients == 0) {
        let transfer =
            Transfer::from_cicp(cicp.transfer_characteristics).unwrap_or(Transfer::Unknown);
        let range = if cicp.full_range {
            SignalRange::Full
        } else {
            SignalRange::Narrow
        };
        let color = if gray {
            ColorSpace::gray(transfer, range, alpha, None)
        } else {
            ColorSpace::rgb(
                Primaries::from_cicp(cicp.color_primaries).unwrap_or(Primaries::Unknown),
                transfer,
                range,
                alpha,
                None,
            )
        };
        spec = PixelFormat::new(layout, color).map_err(bad_data)?;
    } else if let Some(icc) = &info.icc_profile {
        let expected_cs = if gray {
            IccColorSpace::Gray
        } else {
            IccColorSpace::Rgb
        };
        if IccColorSpace::from_icc(icc) == Some(expected_cs) {
            let profile: alloc::sync::Arc<[u8]> = alloc::sync::Arc::from(icc.as_slice());
            let color = ColorSpace::from_icc(profile, alpha, RenderingIntent::default())
                .map_err(bad_data)?;
            spec = PixelFormat::new(layout, color).map_err(bad_data)?;
        }
    } else if info.srgb_intent.is_none() {
        if let Some(gamma) = info
            .source_gamma
            .and_then(|g| Gamma::from_encoding_gamma(g as f32 / 100_000.0))
        {
            spec = spec
                .with_transfer(Transfer::Gamma(gamma))
                .map_err(bad_data)?;
        }
        if let Some(chrm) = info.chromaticities {
            let xy = |x, y| (x as f32 / 100_000.0, y as f32 / 100_000.0);
            if let Some(primaries) = CustomPrimaries::new(
                xy(chrm.red_x, chrm.red_y),
                xy(chrm.green_x, chrm.green_y),
                xy(chrm.blue_x, chrm.blue_y),
                xy(chrm.white_x, chrm.white_y),
            ) {
                spec = spec.with_custom_primaries(primaries).map_err(bad_data)?;
            }
        }
    }
    let _ = SampleLayout::RGBA8;

    Ok(ProbedPng {
        width: info.width,
        height: info.height,
        pixel_format: spec,
        bit_depth: info.bit_depth,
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
