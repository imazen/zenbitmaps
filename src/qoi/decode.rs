//! QOI decoder.
//!
//! Headers are parsed via the forked QOI core ([`crate::qoi::rapid_qoi`]);
//! pixel chunks are decoded by the same forked kernel (runs are clamped to
//! the output and carried across blocks/rows via [`QoiDecodeState`]).

use alloc::vec::Vec;
use enough::Stop;

use crate::alloc_util::{self, AllocPref};
use crate::error::{BitmapError, UnsupportedKind};
use crate::qoi::rapid_qoi;

pub(crate) const END_MARKER: [u8; 8] = [0, 0, 0, 0, 0, 0, 0, 1];

/// Maximum pixels processed per cancellation-check block so wide single-row
/// images stay well under the 20 ms cooperative cancellation target.
pub(crate) const CANCEL_BLOCK_PIXELS: usize = 65_536;

/// Parsed QOI header info.
pub(crate) struct QoiHeaderInfo {
    pub width: u32,
    pub height: u32,
    pub has_alpha: bool,
    /// True if the QOI colorspace field signals linear (not sRGB).
    pub is_linear: bool,
}

impl QoiHeaderInfo {
    pub(crate) fn pixel_format(&self) -> zenpixels::PixelFormat {
        let layout = if self.has_alpha {
            crate::PixelLayout::Rgba8
        } else {
            crate::PixelLayout::Rgb8
        };
        let format = layout.default_format();
        if self.is_linear {
            format
                .with_transfer(zenpixels::Transfer::Linear)
                .expect("RGB may carry linear samples")
        } else {
            format
        }
    }
}

/// Map [`rapid_qoi::DecodeError`] to [`BitmapError`] variant-by-variant.
fn map_decode_header_error(e: rapid_qoi::DecodeError) -> BitmapError {
    use rapid_qoi::DecodeError as E;
    match e {
        E::NotEnoughData => BitmapError::UnexpectedEof,
        E::InvalidMagic => BitmapError::UnrecognizedFormat,
        E::InvalidChannelsValue => BitmapError::UnsupportedVariant(
            UnsupportedKind::Feature,
            "QOI channels value must be 3 or 4".into(),
        ),
        E::InvalidColorSpaceValue => BitmapError::UnsupportedVariant(
            UnsupportedKind::Feature,
            "QOI color space value must be 0 or 1".into(),
        ),
    }
}

/// Parse QOI header, returning dimensions, alpha, and colorspace.
pub(crate) fn parse_header(data: &[u8]) -> crate::Result<QoiHeaderInfo> {
    let qoi = rapid_qoi::Qoi::decode_header(data)
        .map_err(|e| whereat::at!(map_decode_header_error(e)))?;

    if qoi.width == 0 {
        return Err(whereat::at!(BitmapError::InvalidHeader(
            "QOI width is zero".into()
        )));
    }
    if qoi.height == 0 {
        return Err(whereat::at!(BitmapError::InvalidHeader(
            "QOI height is zero".into()
        )));
    }

    let is_linear = matches!(qoi.colors, rapid_qoi::Colors::Rgb | rapid_qoi::Colors::Rgba);

    Ok(QoiHeaderInfo {
        width: qoi.width,
        height: qoi.height,
        has_alpha: qoi.colors.has_alpha(),
        is_linear,
    })
}

/// Decode QOI pixel data with bounded-block cancellation (safe for wide single-row images).
pub(crate) fn decode_pixels(
    data: &[u8],
    width: u32,
    height: u32,
    has_alpha: bool,
    alloc_pref: AllocPref,
    strict: bool,
    stop: &dyn Stop,
) -> crate::Result<Vec<u8>> {
    let channels: usize = if has_alpha { 4 } else { 3 };
    let row_bytes = (width as usize)
        .checked_mul(channels)
        .ok_or_else(|| whereat::at!(BitmapError::DimensionsTooLarge { width, height }))?;
    let total_bytes = row_bytes
        .checked_mul(height as usize)
        .ok_or_else(|| whereat::at!(BitmapError::DimensionsTooLarge { width, height }))?;

    let mut output = alloc_util::alloc_zeroed(alloc_pref, true, total_bytes)?;

    let encoded = data
        .get(14..)
        .ok_or_else(|| whereat::at!(BitmapError::UnexpectedEof))?;

    let mut state = QoiDecodeState::new();
    let mut offset = 0;
    let block_bytes = CANCEL_BLOCK_PIXELS * channels;
    let mut pixels_since_check = 0usize;

    let mut decode_chunks = |out: &mut [u8]| -> crate::Result<()> {
        for chunk in out.chunks_mut(block_bytes) {
            if pixels_since_check == 0 || pixels_since_check >= CANCEL_BLOCK_PIXELS {
                stop.check()
                    .map_err(|r| whereat::at!(BitmapError::from(r)))?;
                pixels_since_check = 0;
            }
            let consumed = if has_alpha {
                state.decode_into::<4>(&encoded[offset..], chunk)
            } else {
                state.decode_into::<3>(&encoded[offset..], chunk)
            }
            .map_err(|()| whereat::at!(BitmapError::UnexpectedEof))?;
            offset += consumed;
            pixels_since_check += chunk.len() / channels;
        }
        Ok(())
    };

    for row_idx in 0..height as usize {
        let row_start = row_idx * row_bytes;
        decode_chunks(&mut output[row_start..row_start + row_bytes])?;
    }

    // Raster completeness (no run overflowing past image dimensions) applies
    // regardless of strict trailer policy.
    state.validate_complete()?;
    if strict {
        state.validate_end(&encoded[offset..])?;
    }
    Ok(output)
}

/// Streaming QOI decode state carried across output chunks and rows.
pub(crate) struct QoiDecodeState {
    index: [[u8; 4]; 64],
    px: [u8; 4],
    run: usize,
}

impl QoiDecodeState {
    /// Fresh QOI decode state per spec: zeroed index, opaque black previous pixel.
    #[inline]
    pub(crate) fn new() -> Self {
        Self {
            index: [[0; 4]; 64],
            px: [0, 0, 0, 255],
            run: 0,
        }
    }

    /// Reject any final `QOI_OP_RUN` that extends beyond the declared image dimensions.
    pub(crate) fn validate_complete(&self) -> crate::Result<()> {
        if self.run != 0 {
            return Err(whereat::at!(BitmapError::InvalidData(
                "QOI run exceeds image dimensions".into()
            )));
        }
        Ok(())
    }

    /// Validate raster completeness plus strict 8-byte end marker and no trailing bytes.
    pub(crate) fn validate_end(&self, remaining: &[u8]) -> crate::Result<()> {
        self.validate_complete()?;
        if remaining.len() < END_MARKER.len() {
            return Err(whereat::at!(BitmapError::UnexpectedEof));
        }
        if remaining != END_MARKER {
            return Err(whereat::at!(BitmapError::InvalidData(
                "QOI requires an end marker with no trailing bytes".into()
            )));
        }
        Ok(())
    }

    /// Decode QOI chunks from `bytes` into `out`, filling exactly `out.len()` bytes.
    pub(crate) fn decode_into<const N: usize>(
        &mut self,
        bytes: &[u8],
        out: &mut [u8],
    ) -> Result<usize, ()> {
        rapid_qoi::Qoi::decode_range::<N>(&mut self.index, &mut self.px, &mut self.run, bytes, out)
            .map_err(|_| ())
    }

    /// Decode available complete QOI opcodes from `bytes` into `out`.
    /// Returns `(bytes_consumed, pixels_written)`.
    pub(crate) fn decode_partial<const N: usize>(
        &mut self,
        bytes: &[u8],
        out: &mut [u8],
    ) -> (usize, usize) {
        rapid_qoi::Qoi::decode_partial::<N>(
            &mut self.index,
            &mut self.px,
            &mut self.run,
            bytes,
            out,
        )
    }
}
