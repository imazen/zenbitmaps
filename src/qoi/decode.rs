//! QOI decoder.
//!
//! Headers are parsed via the vendored QOI core ([`crate::qoi::rapid_qoi`]);
//! pixel chunks are decoded by the same vendored `decode_range` kernel (runs
//! are clamped to the output and carried across rows via [`QoiDecodeState`]).

use alloc::vec::Vec;
use enough::Stop;

use crate::alloc_util::{self, AllocPref};
use crate::error::{BitmapError, UnsupportedKind};
use crate::qoi::rapid_qoi;

pub(crate) const END_MARKER: [u8; 8] = [0, 0, 0, 0, 0, 0, 0, 1];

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

/// Map the vendored decoder's [`rapid_qoi::DecodeError`] to the crate's own
/// [`BitmapError`], variant-by-variant, instead of stringifying it via
/// `{e:?}` — so a truncated buffer categorizes as
/// [`BitmapError::UnexpectedEof`] (incomplete client input) rather than a
/// generic malformed-header string, and a non-QOI buffer categorizes as
/// [`BitmapError::UnrecognizedFormat`] rather than "invalid header".
fn map_decode_header_error(e: rapid_qoi::DecodeError) -> BitmapError {
    use rapid_qoi::DecodeError as E;
    match e {
        // Too few bytes for even a 14-byte QOI header — an incomplete
        // request, not a malformed one.
        E::NotEnoughData => BitmapError::UnexpectedEof,
        // First 4 bytes aren't "qoif" — this isn't a QOI file at all.
        E::InvalidMagic => BitmapError::UnrecognizedFormat,
        // Header is QOI-shaped but a field is out of the spec'd range —
        // recognized container, unsupported header value.
        E::InvalidChannelsValue => BitmapError::UnsupportedVariant(
            UnsupportedKind::Feature,
            "QOI channels value must be 3 or 4".into(),
        ),
        E::InvalidColorSpaceValue => BitmapError::UnsupportedVariant(
            UnsupportedKind::Feature,
            "QOI color space value must be 0 or 1".into(),
        ),
        // Not producible by `decode_header` (only by a buffer-writing decode
        // call this crate never makes here) — kept for match exhaustiveness.
        E::OutputIsTooSmall => {
            BitmapError::InvalidData("QOI decode_header: unexpected output-size error".into())
        }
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

/// Decode QOI pixel data with row-level cancellation.
///
/// The output buffer is sized from the (untrusted) header dimensions →
/// `alloc_pref` with site default `true` (fallible).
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

    // Row-level streaming decode with cancellation checks, using the vendored
    // QOI kernel via `QoiDecodeState` (runs are clamped to the remaining output
    // and carried across rows).
    let encoded = data
        .get(14..)
        .ok_or_else(|| whereat::at!(BitmapError::UnexpectedEof))?;

    let mut state = QoiDecodeState::new();
    let mut offset = 0;
    if has_alpha {
        for row_idx in 0..height as usize {
            if row_idx % 16 == 0 {
                stop.check()
                    .map_err(|r| whereat::at!(BitmapError::from(r)))?;
            }
            let row_start = row_idx * row_bytes;
            let row_end = row_start + row_bytes;
            let consumed = state
                .decode_into::<4>(&encoded[offset..], &mut output[row_start..row_end])
                .map_err(|()| whereat::at!(BitmapError::UnexpectedEof))?;
            offset += consumed;
        }
    } else {
        for row_idx in 0..height as usize {
            if row_idx % 16 == 0 {
                stop.check()
                    .map_err(|r| whereat::at!(BitmapError::from(r)))?;
            }
            let row_start = row_idx * row_bytes;
            let row_end = row_start + row_bytes;
            let consumed = state
                .decode_into::<3>(&encoded[offset..], &mut output[row_start..row_end])
                .map_err(|()| whereat::at!(BitmapError::UnexpectedEof))?;
            offset += consumed;
        }
    }

    if strict {
        state.validate_end(&encoded[offset..])?;
    }
    Ok(output)
}

/// Streaming QOI decode state carried across output chunks (rows).
///
/// Each stored pixel has four channels. This is a thin
/// wrapper around the vendored [`rapid_qoi::Qoi::decode_range`] kernel: it owns
/// the running index array, the previous pixel, and any run-length left over
/// from a `QOI_OP_RUN` that did not fit in the previous output chunk. The
/// vendored kernel clamps runs to the remaining output and reports the unfilled
/// remainder, so a run that spans multiple rows decodes correctly.
pub(crate) struct QoiDecodeState {
    /// Running array of previously seen pixels, indexed by the QOI hash.
    index: [[u8; 4]; 64],
    /// Previous pixel value.
    px: [u8; 4],
    /// Run-length remaining from a `QOI_OP_RUN` that did not fit in the
    /// previous output chunk.
    run: usize,
}

impl QoiDecodeState {
    /// Create fresh decode state per the QOI spec: the running index array is
    /// zero-initialized and the previous pixel starts at opaque black
    /// `{0,0,0,255}` (alpha implicit for RGB).
    #[inline]
    pub(crate) fn new() -> Self {
        Self {
            index: [[0; 4]; 64],
            px: [0, 0, 0, 255],
            run: 0,
        }
    }

    pub(crate) fn validate_end(&self, remaining: &[u8]) -> crate::Result<()> {
        if self.run != 0 {
            return Err(whereat::at!(BitmapError::InvalidData(
                "QOI run exceeds image dimensions".into()
            )));
        }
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

    /// Decode QOI chunks from `bytes` into `out`, filling exactly `out.len()`
    /// bytes (which must be a whole multiple of `N`).
    ///
    /// Returns the number of bytes consumed from `bytes`. Decode state
    /// (`index`, `px`, `run`) is carried in `self` so the next call resumes
    /// where this one left off.
    ///
    /// Returns `Err(())` on truncated input (a chunk that needs more bytes than
    /// are available).
    pub(crate) fn decode_into<const N: usize>(
        &mut self,
        bytes: &[u8],
        out: &mut [u8],
    ) -> Result<usize, ()> {
        rapid_qoi::Qoi::decode_range::<N>(&mut self.index, &mut self.px, &mut self.run, bytes, out)
            .map_err(|_| ())
    }
}
