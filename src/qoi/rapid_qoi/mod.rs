//! Forked QOI codec core (descriptor, pixel traits, color space).
//!
//! Forked from rapid-qoi v0.6.x (<https://github.com/zakarumych/rapid-qoi>),
//! © zakarumych, licensed MIT OR Apache-2.0. zenbitmaps ships LICENSE-MIT and
//! LICENSE-APACHE covering this code.
//!
//! Key differences from upstream `rapid-qoi 0.6.3`:
//! - Decoder preserves full RGBA hash state even when emitting 3-channel RGB,
//!   and updates the running color index after `QOI_OP_INDEX` (zero slot) and
//!   `QOI_OP_RUN` so index collisions match the QOI 1.0 specification.
//! - Encoder always emits `QOI_OP_RUN` for pending runs instead of substituting
//!   a second `QOI_OP_INDEX` opcode (fixes consecutive `INDEX` spec violation).
//! - Adds `decode_partial` for resumable pre-EOF incremental decoding and
//!   removes unused upstream entry points, `Pixel` accessors, and the
//!   infinite-loop `unreachable()` helper.

use core::fmt::{self, Display};

mod decode;
mod encode;

pub(crate) use decode::DecodeError;
pub(crate) use encode::EncodeError;

const QOI_OP_INDEX: u8 = 0x00; /* 00xxxxxx */
const QOI_OP_DIFF: u8 = 0x40; /* 01xxxxxx */
const QOI_OP_LUMA: u8 = 0x80; /* 10xxxxxx */
pub(crate) const QOI_OP_RUN: u8 = 0xc0; /* 11xxxxxx */
const QOI_OP_RGB: u8 = 0xfe; /* 11111110 */
const QOI_OP_RGBA: u8 = 0xff; /* 11111111 */

pub(crate) const QOI_MAGIC: u32 = u32::from_be_bytes(*b"qoif");
pub(crate) const QOI_HEADER_SIZE: usize = 14;
pub(crate) const QOI_PADDING: usize = 8;

/// Minimal pixel interface used by [`Qoi::encode_range`].
pub(crate) trait Pixel: Copy + Eq {
    fn var(&self, prev: &Self) -> Var;

    fn rgb(&self) -> [u8; 3];

    fn rgba(&self) -> [u8; 4];

    fn a(&self) -> u8;

    fn hash(&self) -> u8;
}

impl Pixel for [u8; 3] {
    #[inline]
    fn var(&self, prev: &Self) -> Var {
        Var {
            r: self[0].wrapping_sub(prev[0]),
            g: self[1].wrapping_sub(prev[1]),
            b: self[2].wrapping_sub(prev[2]),
        }
    }

    #[inline]
    fn rgb(&self) -> [u8; 3] {
        *self
    }

    #[inline]
    fn rgba(&self) -> [u8; 4] {
        [self[0], self[1], self[2], 255]
    }

    #[inline]
    fn a(&self) -> u8 {
        255
    }

    #[inline]
    fn hash(&self) -> u8 {
        let [r, g, b] = *self;
        let v = u32::from_ne_bytes([r, g, b, 0xff]);
        let s = (((v as u64) << 32) | (v as u64)) & 0xFF00FF0000FF00FF;

        (s.wrapping_mul(0x0C001C000014002C_u64.to_le()) >> 58) as u8
    }
}

impl Pixel for [u8; 4] {
    #[inline]
    fn var(&self, prev: &Self) -> Var {
        let [r, g, b, a] = *self;
        let [pr, pg, pb, pa] = *prev;
        debug_assert_eq!(a, pa);

        Var {
            r: r.wrapping_sub(pr),
            g: g.wrapping_sub(pg),
            b: b.wrapping_sub(pb),
        }
    }

    #[inline]
    fn rgb(&self) -> [u8; 3] {
        let [r, g, b, _] = *self;
        [r, g, b]
    }

    #[inline]
    fn rgba(&self) -> [u8; 4] {
        *self
    }

    #[inline]
    fn a(&self) -> u8 {
        self[3]
    }

    #[inline]
    fn hash(&self) -> u8 {
        let v = u32::from_ne_bytes(*self);
        let s = (((v as u64) << 32) | (v as u64)) & 0xFF00FF0000FF00FF;

        (s.wrapping_mul(0x0C001C000014002C_u64.to_le()) >> 58) as u8
    }
}

/// Wrapping RGB difference between two pixels.
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub(crate) struct Var {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Var {
    #[inline]
    fn diff(&self) -> Option<u8> {
        let r = self.r.wrapping_add(2);
        let g = self.g.wrapping_add(2);
        let b = self.b.wrapping_add(2);

        match r | g | b {
            0x00..=0x03 => Some(QOI_OP_DIFF | (r << 4) | (g << 2) | b),
            _ => None,
        }
    }

    #[inline]
    fn luma(&self) -> Option<[u8; 2]> {
        let r = self.r.wrapping_add(8).wrapping_sub(self.g);
        let g = self.g.wrapping_add(32);
        let b = self.b.wrapping_add(8).wrapping_sub(self.g);

        match (r | b, g) {
            (0x00..=0x0F, 0x00..=0x3F) => Some([QOI_OP_LUMA | g, (r << 4) | b]),
            _ => None,
        }
    }
}

/// Image color space variants.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Colors {
    /// sRGB color channels.
    Srgb,

    /// sRGB color channels and linear alpha channel.
    SrgbLinA,

    /// Linear color channels.
    Rgb,

    /// Linear color and alpha channels.
    Rgba,
}

impl Colors {
    pub(crate) const fn from_flags(alpha: bool, linear: bool) -> Self {
        match (alpha, linear) {
            (false, false) => Self::Srgb,
            (true, false) => Self::SrgbLinA,
            (false, true) => Self::Rgb,
            (true, true) => Self::Rgba,
        }
    }

    /// Returns `true` if the color space has an alpha channel.
    #[inline]
    pub(crate) const fn has_alpha(&self) -> bool {
        match self {
            Colors::Rgb | Colors::Srgb => false,
            Colors::Rgba | Colors::SrgbLinA => true,
        }
    }
}

/// QOI header descriptor.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Qoi {
    /// Width of the image in pixels.
    pub width: u32,

    /// Height of the image in pixels.
    pub height: u32,

    /// Image color space.
    pub colors: Colors,
}

#[inline]
#[cold]
const fn cold() {}

#[inline]
const fn likely(b: bool) -> bool {
    if !b {
        cold();
    }
    b
}

#[inline]
const fn unlikely(b: bool) -> bool {
    if b {
        cold();
    }
    b
}
