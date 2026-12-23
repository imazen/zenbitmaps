//! Forked QOI encoder.
//!
//! Forked from rapid-qoi v0.6.x (<https://github.com/zakarumych/rapid-qoi>),
//! © zakarumych, licensed MIT OR Apache-2.0.
//!
//! Local modifications relative to upstream `rapid-qoi 0.6.3`:
//! - Always emits `QOI_OP_RUN` for every pending run (removes upstream's
//!   `run == 1` `QOI_OP_INDEX` substitution, which could emit forbidden
//!   consecutive `QOI_OP_INDEX` opcodes such as `A, B, A, A, B`).
//! - Uses checked arithmetic in [`Qoi::encoded_size_limit`] and returns
//!   [`EncodeError::OutputIsTooSmall`] instead of `unreachable!()`.
//! - Removed unused `encode` / `encode_alloc` wrappers; callers drive
//!   [`Qoi::encode_range`] in bounded blocks for cancellation.

use super::*;

/// Errors that may occur during image encoding.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum EncodeError {
    /// Output buffer is too small to fit the encoded image.
    OutputIsTooSmall,
}

impl Display for EncodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            EncodeError::OutputIsTooSmall => {
                f.write_str("Output buffer is too small to fit encoded image")
            }
        }
    }
}

impl core::error::Error for EncodeError {}

impl Qoi {
    /// Encode a range of pixels into `output`.
    ///
    /// `flush_at_end` emits a pending run when `pixels` ends (the final chunk
    /// of an image). Callers chunking rows or streaming strips pass `false`
    /// until the final chunk so runs carry across chunk/row boundaries and
    /// produce byte-identical output.
    #[inline]
    pub(crate) fn encode_range<const N: usize>(
        index: &mut [[u8; 4]; 64],
        px_prev: &mut [u8; N],
        run: &mut usize,
        pixels: &[u8],
        output: &mut [u8],
        flush_at_end: bool,
    ) -> Result<usize, EncodeError>
    where
        [u8; N]: Pixel,
    {
        let mut rest = &mut *output;

        assert_eq!(pixels.len() % N, 0);

        let (mut pixels, rem) = pixels.as_chunks::<N>();
        debug_assert!(rem.is_empty());

        loop {
            match pixels {
                [px, tail @ ..] => {
                    pixels = tail;
                    if likely(rest.len() > 7) {
                        if *px == *px_prev {
                            if *run == 61 || unlikely(flush_at_end && pixels.is_empty()) {
                                rest[0] = QOI_OP_RUN | (*run as u8);
                                rest = &mut rest[1..];
                                *run = 0;
                            } else {
                                *run += 1;
                            }
                        } else {
                            // Always emit QOI_OP_RUN for pending repeats; emitting
                            // QOI_OP_INDEX when run == 1 can produce forbidden
                            // consecutive INDEX opcodes (e.g. RGB A,B,A,A,B).
                            if *run > 0 {
                                rest[0] = QOI_OP_RUN | (*run - 1) as u8;
                                rest = &mut rest[1..];
                                *run = 0;
                            }

                            match rest {
                                [b1, b2, b3, b4, b5, ..] => {
                                    let index_pos = px.hash();

                                    if index[index_pos as usize] == px.rgba() {
                                        *b1 = QOI_OP_INDEX | index_pos;
                                        rest = &mut rest[1..];
                                    } else {
                                        index[index_pos as usize] = px.rgba();

                                        if N == 4 && px_prev.a() != px.a() {
                                            cold();
                                            let [r, g, b, a] = px.rgba();
                                            *b1 = QOI_OP_RGBA;
                                            *b2 = r;
                                            *b3 = g;
                                            *b4 = b;
                                            *b5 = a;
                                            rest = &mut rest[5..];
                                        } else {
                                            let v = px.var(px_prev);

                                            if let Some(diff) = v.diff() {
                                                *b1 = diff;
                                                rest = &mut rest[1..];
                                            } else if let Some([lu, ma]) = v.luma() {
                                                *b1 = lu;
                                                *b2 = ma;
                                                rest = &mut rest[2..];
                                            } else {
                                                let [r, g, b] = px.rgb();
                                                *b1 = QOI_OP_RGB;
                                                *b2 = r;
                                                *b3 = g;
                                                *b4 = b;
                                                rest = &mut rest[4..];
                                            }
                                        }
                                    }
                                    *px_prev = *px;
                                }
                                _ => {
                                    cold();
                                    return Err(EncodeError::OutputIsTooSmall);
                                }
                            }
                        }
                    } else {
                        return Err(EncodeError::OutputIsTooSmall);
                    }
                }
                [] => {
                    cold();
                    break;
                }
            }
        }

        let tail = rest.len();
        Ok(output.len() - tail)
    }

    /// Maximum encoded byte length for this image, or `None` on `usize` overflow.
    #[inline]
    pub(crate) fn encoded_size_limit(&self) -> Option<usize> {
        let per_px = usize::from(self.colors.has_alpha()) + 4;
        (self.width as usize)
            .checked_mul(self.height as usize)
            .and_then(|px| px.checked_mul(per_px))
            .and_then(|body| body.checked_add(QOI_HEADER_SIZE + QOI_PADDING))
    }
}
