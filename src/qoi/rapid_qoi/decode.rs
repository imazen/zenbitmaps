//! Forked QOI decoder.
//!
//! Forked from rapid-qoi v0.6.x (<https://github.com/zakarumych/rapid-qoi>),
//! © zakarumych, licensed MIT OR Apache-2.0.
//!
//! Local modifications relative to upstream `rapid-qoi 0.6.3`:
//! - Preserves full RGBA hash state even when writing 3-channel RGB output.
//! - Updates the running color index after `QOI_OP_INDEX` (zero slot) and
//!   `QOI_OP_RUN` so index collisions match the QOI 1.0 specification.
//! - Provides [`Qoi::decode_partial`] (returning `(bytes_consumed, pixels_written)`)
//!   for resumable pre-EOF incremental decoding.
//! - Removed unused `decode`, `decode_skip_header`, `decode_alloc`,
//!   `decoded_size`, and `DecodeError::OutputIsTooSmall`.

use core::convert::TryInto;

use super::*;

/// Errors that may occur during QOI header decoding.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum DecodeError {
    /// Buffer does not contain enough encoded data.
    NotEnoughData,

    /// Encoded header contains invalid magic value (must be `b"qoif"`).
    InvalidMagic,

    /// Encoded header contains invalid channels value (must be `3` or `4`).
    InvalidChannelsValue,

    /// Encoded header contains invalid color space value (must be `0` or `1`).
    InvalidColorSpaceValue,
}

impl Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DecodeError::NotEnoughData => {
                f.write_str("Buffer does not contain enough encoded data")
            }
            DecodeError::InvalidMagic => f.write_str("Encoded header contains invalid magic value"),
            DecodeError::InvalidChannelsValue => {
                f.write_str("Encoded header contains invalid channels number. Must be 3 or 4")
            }
            DecodeError::InvalidColorSpaceValue => {
                f.write_str("Encoded header contains invalid color space value. Must be 0 or 1")
            }
        }
    }
}

impl core::error::Error for DecodeError {}

#[inline]
fn hash_rgba(px: [u8; 4]) -> u8 {
    let v = u32::from_ne_bytes(px);
    let s = (((v as u64) << 32) | (v as u64)) & 0xFF00FF0000FF00FF;
    (s.wrapping_mul(0x0C001C000014002C_u64.to_le()) >> 58) as u8
}

#[inline]
fn add_rgb(px: &mut [u8; 4], dr: u8, dg: u8, db: u8) {
    px[0] = px[0].wrapping_add(dr);
    px[1] = px[1].wrapping_add(dg);
    px[2] = px[2].wrapping_add(db);
}

impl Qoi {
    /// Parse the 14-byte QOI header.
    pub(crate) fn decode_header(bytes: &[u8]) -> Result<Self, DecodeError> {
        if bytes.len() < QOI_HEADER_SIZE {
            return Err(DecodeError::NotEnoughData);
        }

        let magic = u32::from_be_bytes(bytes[0..4].try_into().unwrap());
        if magic != QOI_MAGIC {
            return Err(DecodeError::InvalidMagic);
        }

        let w = u32::from_be_bytes(bytes[4..8].try_into().unwrap());
        let h = u32::from_be_bytes(bytes[8..12].try_into().unwrap());

        let channels = bytes[12];
        let colors = bytes[13];

        Ok(Qoi {
            width: w,
            height: h,
            colors: match (channels, colors) {
                (3, 0) => Colors::Srgb,
                (4, 0) => Colors::SrgbLinA,
                (3, 1) => Colors::Rgb,
                (4, 1) => Colors::Rgba,
                (_, 0 | 1) => return Err(DecodeError::InvalidChannelsValue),
                (_, _) => return Err(DecodeError::InvalidColorSpaceValue),
            },
        })
    }

    /// Decode complete QOI opcodes from `bytes` into `pixels`, stopping cleanly
    /// if the remaining slice cannot complete the next opcode.
    ///
    /// Returns `(bytes_consumed, pixels_written)`.
    #[inline]
    pub(crate) fn decode_partial<const N: usize>(
        index: &mut [[u8; 4]; 64],
        ppx: &mut [u8; 4],
        prun: &mut usize,
        bytes: &[u8],
        pixels: &mut [u8],
    ) -> (usize, usize) {
        assert_eq!(pixels.len() % N, 0);

        let (mut pixels, rem) = pixels.as_chunks_mut::<N>();
        debug_assert!(rem.is_empty());
        let total_px = pixels.len();

        // `channels` controls output width only; alpha remains in the running
        // previous-pixel and index state even when emitting 3-channel RGB.
        let packed = |px: [u8; 4]| core::array::from_fn(|channel| px[channel]);
        let mut px = *ppx;

        if *prun > 0 {
            let (head, tail) = pixels.split_at_mut((*prun).min(pixels.len()));

            pixels = tail;
            head.fill(packed(px));

            if pixels.is_empty() {
                cold();
                *prun -= head.len();
                return (0, total_px);
            } else {
                *prun = 0;
            }
        }

        let mut rest = bytes;

        loop {
            match pixels {
                [out, tail @ ..] => {
                    pixels = tail;
                    match rest {
                        [b1 @ 0b00000000..=0b00111111, tail @ ..] => {
                            px = index[*b1 as usize];
                            // Unused slots start with transparent black, whose hash is 0.
                            if px == [0; 4] {
                                index[0] = px;
                            }
                            *out = packed(px);
                            rest = tail;
                            continue;
                        }
                        [b1 @ 0b01000000..=0b01111111, tail @ ..] => {
                            let vr = ((b1 >> 4) & 0x03).wrapping_sub(2);
                            let vg = ((b1 >> 2) & 0x03).wrapping_sub(2);
                            let vb = (b1 & 0x03).wrapping_sub(2);
                            add_rgb(&mut px, vr, vg, vb);
                            rest = tail;
                        }
                        [b1 @ 0b10000000..=0b10111111, b2, tail @ ..] => {
                            let vg = (b1 & 0x3f).wrapping_sub(32);
                            let vr = ((b2 >> 4) & 0x0f).wrapping_sub(8).wrapping_add(vg);
                            let vb = (b2 & 0x0f).wrapping_sub(8).wrapping_add(vg);
                            add_rgb(&mut px, vr, vg, vb);
                            rest = tail;
                        }
                        [0b11111110, b2, b3, b4, tail @ ..] => {
                            px[0] = *b2;
                            px[1] = *b3;
                            px[2] = *b4;
                            rest = tail;
                        }
                        [0b11111111, b2, b3, b4, b5, tail @ ..] => {
                            px = [*b2, *b3, *b4, *b5];
                            rest = tail;
                        }
                        [b1 @ 0b11000000..=0b11111101, dtail @ ..] => {
                            index[hash_rgba(px) as usize] = px;
                            let sample = packed(px);
                            *out = sample;
                            let run = *b1 as usize & 0x3f;
                            let (head, tail) = pixels.split_at_mut(run.min(pixels.len()));
                            head.fill(sample);
                            pixels = tail;
                            rest = dtail;

                            if unlikely(pixels.is_empty()) {
                                *prun = run - head.len();
                                break;
                            }

                            continue;
                        }
                        _ => {
                            // Need more input bytes to complete the next opcode.
                            // Re-include the unfilled `out` pixel in the remaining count.
                            *ppx = px;
                            return (bytes.len() - rest.len(), total_px - (pixels.len() + 1));
                        }
                    }

                    index[hash_rgba(px) as usize] = px;
                    *out = packed(px);
                }
                [] => {
                    cold();
                    break;
                }
            }
        }

        *ppx = px;
        (bytes.len() - rest.len(), total_px - pixels.len())
    }

    /// Decode exactly `pixels.len() / N` pixels from `bytes`, failing with
    /// [`DecodeError::NotEnoughData`] if `bytes` ends mid-raster.
    #[inline]
    pub(crate) fn decode_range<const N: usize>(
        index: &mut [[u8; 4]; 64],
        ppx: &mut [u8; 4],
        prun: &mut usize,
        bytes: &[u8],
        pixels: &mut [u8],
    ) -> Result<usize, DecodeError> {
        let (consumed, written) = Self::decode_partial::<N>(index, ppx, prun, bytes, pixels);
        if written * N < pixels.len() {
            Err(DecodeError::NotEnoughData)
        } else {
            Ok(consumed)
        }
    }
}
