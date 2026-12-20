//! Radiance HDR (.hdr / RGBE) encoder.

use alloc::{boxed::Box, vec::Vec};
use enough::Stop;
use whereat::at;
use zenpixels::CustomPrimaries;

use crate::error::{BitmapError, UnsupportedKind};
use crate::pixel::PixelLayout;

/// Pre-computed C0-continuous sRGB u8 -> linear f32 lookup table (256 entries,
/// matching `linear-srgb` bit-for-bit without pulling SIMD/math crates).
const SRGB_U8_TO_LINEAR_BITS: [u32; 256] = [
    0x00000000, 0x399f22b4, 0x3a1f22b4, 0x3a6eb40e, 0x3a9f22b4, 0x3ac6eb61, 0x3aeeb40e, 0x3b0b3e5d,
    0x3b1f22b4, 0x3b33070a, 0x3b46eb61, 0x3b5b5ee7, 0x3b70ff9a, 0x3b83e925, 0x3b8fedd0, 0x3b9c9012,
    0x3ba9d226, 0x3bb7b63b, 0x3bc63e72, 0x3bd56ce5, 0x3be543a3, 0x3bf5c4b0, 0x3c037905, 0x3c0c66d1,
    0x3c15acb2, 0x3c1f4b9a, 0x3c294476, 0x3c339832, 0x3c3e47b4, 0x3c4953de, 0x3c54bd92, 0x3c6085ac,
    0x3c6cad07, 0x3c79347a, 0x3c830e6c, 0x3c89b37b, 0x3c9089cf, 0x3c9791d1, 0x3c9ecbe4, 0x3ca6386d,
    0x3cadd7cf, 0x3cb5aa6b, 0x3cbdb0a1, 0x3cc5ead2, 0x3cce595b, 0x3cd6fc9b, 0x3cdfd4ed, 0x3ce8e2ae,
    0x3cf22638, 0x3cfb9fe5, 0x3d02a807, 0x3d079b85, 0x3d0caa99, 0x3d11d56e, 0x3d171c2e, 0x3d1c7f04,
    0x3d21fe1b, 0x3d27999c, 0x3d2d51b0, 0x3d332681, 0x3d391837, 0x3d3f26fa, 0x3d4552f2, 0x3d4b9c48,
    0x3d520322, 0x3d5887a8, 0x3d5f2a00, 0x3d65ea51, 0x3d6cc8c2, 0x3d73c577, 0x3d7ae097, 0x3d810d24,
    0x3d84b956, 0x3d8874f6, 0x3d8c4015, 0x3d901ac6, 0x3d94051a, 0x3d97ff24, 0x3d9c08f4, 0x3da0229e,
    0x3da44c33, 0x3da885c3, 0x3daccf61, 0x3db1291d, 0x3db5930a, 0x3dba0d36, 0x3dbe97b5, 0x3dc33296,
    0x3dc7ddeb, 0x3dcc99c3, 0x3dd16630, 0x3dd64341, 0x3ddb3108, 0x3de02f94, 0x3de53ef6, 0x3dea5f3e,
    0x3def907a, 0x3df4d2bd, 0x3dfa2615, 0x3dff8a91, 0x3e028021, 0x3e05439c, 0x3e080fc1, 0x3e0ae497,
    0x3e0dc226, 0x3e10a876, 0x3e13978f, 0x3e168f77, 0x3e199037, 0x3e1c99d5, 0x3e1fac5a, 0x3e22c7cd,
    0x3e25ec34, 0x3e291998, 0x3e2c5000, 0x3e2f8f72, 0x3e32d7f6, 0x3e362994, 0x3e398452, 0x3e3ce838,
    0x3e40554c, 0x3e43cb96, 0x3e474b1d, 0x3e4ad3e7, 0x3e4e65fc, 0x3e520163, 0x3e55a622, 0x3e595440,
    0x3e5d0bc5, 0x3e60ccb6, 0x3e64971c, 0x3e686afb, 0x3e6c485d, 0x3e702f46, 0x3e741fbd, 0x3e7819ca,
    0x3e7c1d73, 0x3e80155f, 0x3e8220d9, 0x3e84312b, 0x3e864658, 0x3e886063, 0x3e8a7f50, 0x3e8ca321,
    0x3e8ecbdb, 0x3e90f97f, 0x3e932c12, 0x3e956397, 0x3e97a00f, 0x3e99e180, 0x3e9c27ec, 0x3e9e7355,
    0x3ea0c3c0, 0x3ea3192f, 0x3ea573a6, 0x3ea7d327, 0x3eaa37b5, 0x3eaca154, 0x3eaf1006, 0x3eb183cf,
    0x3eb3fcb2, 0x3eb67ab1, 0x3eb8fdd0, 0x3ebb8612, 0x3ebe1379, 0x3ec0a609, 0x3ec33dc4, 0x3ec5daae,
    0x3ec87cc9, 0x3ecb2419, 0x3ecdd0a0, 0x3ed08261, 0x3ed33960, 0x3ed5f59e, 0x3ed8b71f, 0x3edb7de7,
    0x3ede49f6, 0x3ee11b52, 0x3ee3f1fb, 0x3ee6cdf6, 0x3ee9af45, 0x3eec95eb, 0x3eef81ea, 0x3ef27346,
    0x3ef56a01, 0x3ef8661e, 0x3efb67a0, 0x3efe6e8a, 0x3f00bd6f, 0x3f024650, 0x3f03d1e8, 0x3f05603a,
    0x3f06f146, 0x3f08850f, 0x3f0a1b95, 0x3f0bb4d9, 0x3f0d50de, 0x3f0eefa4, 0x3f10912d, 0x3f12357a,
    0x3f13dc8d, 0x3f158666, 0x3f173307, 0x3f18e272, 0x3f1a94a7, 0x3f1c49a9, 0x3f1e0178, 0x3f1fbc16,
    0x3f217983, 0x3f2339c2, 0x3f24fcd4, 0x3f26c2b9, 0x3f288b74, 0x3f2a5705, 0x3f2c256e, 0x3f2df6af,
    0x3f2fcacb, 0x3f31a1c3, 0x3f337b98, 0x3f35584a, 0x3f3737dc, 0x3f391a4f, 0x3f3affa3, 0x3f3ce7db,
    0x3f3ed2f7, 0x3f40c0f9, 0x3f42b1e1, 0x3f44a5b2, 0x3f469c6c, 0x3f489611, 0x3f4a92a2, 0x3f4c921f,
    0x3f4e948b, 0x3f5099e7, 0x3f52a233, 0x3f54ad71, 0x3f56bba2, 0x3f58ccc8, 0x3f5ae0e3, 0x3f5cf7f5,
    0x3f5f11ff, 0x3f612f03, 0x3f634f00, 0x3f6571fa, 0x3f6797f0, 0x3f69c0e4, 0x3f6becd7, 0x3f6e1bca,
    0x3f704dbf, 0x3f7282b7, 0x3f74bab3, 0x3f76f5b4, 0x3f7933ba, 0x3f7b74c9, 0x3f7db8df, 0x3f800000,
];

#[inline]
fn srgb_u8_to_linear(v: u8) -> f32 {
    f32::from_bits(SRGB_U8_TO_LINEAR_BITS[v as usize])
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum HdrSamples {
    LinearF32,
    XyzF32,
    LinearU8,
    SrgbU8,
}

impl HdrSamples {
    fn bytes_per_pixel(self) -> usize {
        if matches!(self, Self::LinearF32 | Self::XyzF32) {
            12
        } else {
            3
        }
    }
}

struct ByteCounter(usize);
impl core::fmt::Write for ByteCounter {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        self.0 += s.len();
        Ok(())
    }
}

struct VecWriter<'a>(&'a mut Vec<u8>);
impl core::fmt::Write for VecWriter<'_> {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        self.0.extend_from_slice(s.as_bytes());
        Ok(())
    }
}

struct StackText<const N: usize> {
    buf: [u8; N],
    len: usize,
}
impl<const N: usize> StackText<N> {
    const fn new() -> Self {
        Self {
            buf: [0; N],
            len: 0,
        }
    }
    fn as_str(&self) -> &str {
        core::str::from_utf8(&self.buf[..self.len]).unwrap_or("")
    }
}
impl<const N: usize> core::fmt::Write for StackText<N> {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        let bytes = s.as_bytes();
        let end = self.len.checked_add(bytes.len()).ok_or(core::fmt::Error)?;
        if end > N {
            return Err(core::fmt::Error);
        }
        self.buf[self.len..end].copy_from_slice(bytes);
        self.len = end;
        Ok(())
    }
}

fn write_color_header_to(
    out: &mut impl core::fmt::Write,
    samples: HdrSamples,
    primaries: Option<&CustomPrimaries>,
) {
    let _ = out.write_str("#?RADIANCE\n");
    if samples == HdrSamples::XyzF32 {
        let _ = out.write_str("FORMAT=32-bit_rle_xyze\n");
    } else {
        let _ = out.write_str("FORMAT=32-bit_rle_rgbe\n");
    }
    if let Some(primaries) = primaries {
        let (rx, ry) = primaries.red().xy();
        let (gx, gy) = primaries.green().xy();
        let (bx, by) = primaries.blue().xy();
        let (wx, wy) = primaries.white_point().xy();
        let _ = core::fmt::write(
            out,
            format_args!("PRIMARIES={rx} {ry} {gx} {gy} {bx} {by} {wx} {wy}\n"),
        );
    } else if samples != HdrSamples::XyzF32 {
        let _ = out.write_str("PRIMARIES=0.64 0.33 0.30 0.60 0.15 0.06 0.3127 0.3290\n");
    }
}

#[cfg(feature = "zencodec")]
fn write_header_to(
    out: &mut impl core::fmt::Write,
    width: u32,
    height: u32,
    samples: HdrSamples,
    primaries: Option<&CustomPrimaries>,
) {
    write_color_header_to(out, samples, primaries);
    let _ = core::fmt::write(out, format_args!("\n-Y {height} +X {width}\n"));
}

/// Encode pixel data as Radiance HDR (RGBE with new-style RLE).
///
/// Accepts `RgbF32` (12 bytes/pixel, 3×f32) or `Rgb8` (converted via /255.0).
/// The header and resolution line [`encode_hdr`] writes; scanlines follow.
#[cfg(all(test, feature = "zencodec"))]
pub(crate) fn write_header(
    out: &mut Vec<u8>,
    width: u32,
    height: u32,
    samples: HdrSamples,
    primaries: Option<&CustomPrimaries>,
) {
    write_header_to(&mut VecWriter(out), width, height, samples, primaries);
}

/// Measure and allocate a Radiance header in a single exact-capacity `Vec`,
/// checking `hdr_len + scratch_est <= max_memory_bytes` before allocating.
#[cfg(feature = "zencodec")]
pub(crate) fn allocate_header_bounded(
    width: u32,
    height: u32,
    samples: HdrSamples,
    primaries: Option<&CustomPrimaries>,
    scratch_est: usize,
    limits: Option<&crate::Limits>,
) -> crate::Result<Vec<u8>> {
    let mut counter = ByteCounter(0);
    write_header_to(&mut counter, width, height, samples, primaries);
    let hdr_len = counter.0;
    crate::limits::check_encode_memory(hdr_len.saturating_add(scratch_est), limits)?;
    let mut out = Vec::new();
    out.try_reserve_exact(hdr_len)
        .map_err(|_| at!(BitmapError::OutOfMemory("HDR header".into())))?;
    write_header_to(&mut VecWriter(&mut out), width, height, samples, primaries);
    Ok(out)
}

#[cfg(feature = "zencodec")]
#[allow(clippy::too_many_arguments)]
pub(crate) fn encode_hdr_with_limits(
    pixels: &[u8],
    width: u32,
    height: u32,
    samples: HdrSamples,
    primaries: Option<&CustomPrimaries>,
    live_bytes: usize,
    limits: Option<&crate::Limits>,
    stop: &dyn Stop,
) -> crate::Result<Vec<u8>> {
    let w = width as usize;
    let h = height as usize;
    let bpp = samples.bytes_per_pixel();
    let expected = w
        .checked_mul(h)
        .and_then(|wh| wh.checked_mul(bpp))
        .ok_or_else(|| at!(BitmapError::DimensionsTooLarge { width, height }))?;
    if pixels.len() < expected {
        return Err(at!(BitmapError::BufferTooSmall {
            needed: expected,
            actual: pixels.len(),
        }));
    }

    stop.check().map_err(|r| at!(BitmapError::from(r)))?;

    let mut counter = ByteCounter(0);
    write_header_to(&mut counter, width, height, samples, primaries);
    let hdr_len = counter.0;
    let scratch_est = EncodeScratch::estimated_heap_bytes(w, h, samples);

    let (mut out, mut scratch, max_out) = if let Some(max) = limits.and_then(|l| l.max_memory_bytes)
    {
        crate::limits::check_encode_memory(
            live_bytes
                .saturating_add(scratch_est)
                .saturating_add(hdr_len),
            limits,
        )?;
        let scratch = EncodeScratch::new(w, h, samples)?;
        let used = live_bytes.saturating_add(scratch.heap_bytes()) as u64;
        let Some(avail_u64) = max.checked_sub(used) else {
            return Err(at!(BitmapError::LimitExceeded(alloc::format!(
                "HDR encode memory {used} bytes exceeds memory limit {max}"
            ))));
        };
        let avail = usize::try_from(avail_u64).unwrap_or(usize::MAX);
        if hdr_len > avail {
            return Err(at!(BitmapError::LimitExceeded(alloc::format!(
                "HDR encode memory {} bytes exceeds memory limit {max}",
                used.saturating_add(hdr_len as u64)
            ))));
        }
        let mut out = Vec::new();
        out.try_reserve_exact(hdr_len)
            .map_err(|_| at!(BitmapError::OutOfMemory("HDR output allocation".into())))?;
        write_header_to(&mut VecWriter(&mut out), width, height, samples, primaries);
        (out, scratch, Some(avail))
    } else {
        // Compressed data is roughly four bytes per pixel.
        let est_size = w
            .checked_mul(h)
            .and_then(|pixels| pixels.checked_mul(4))
            .and_then(|bytes| bytes.checked_add(hdr_len))
            .ok_or_else(|| at!(BitmapError::DimensionsTooLarge { width, height }))?;
        let mut out = Vec::new();
        out.try_reserve_exact(est_size)
            .map_err(|_| at!(BitmapError::OutOfMemory("HDR output allocation".into())))?;
        write_header_to(&mut VecWriter(&mut out), width, height, samples, primaries);
        let scratch = EncodeScratch::new(w, h, samples)?;
        (out, scratch, None)
    };

    write_hdr_rows_with_scratch(pixels, w, h, samples, &mut scratch, &mut out, max_out, stop)?;
    Ok(out)
}

#[cfg(all(test, feature = "zencodec"))]
pub(crate) fn encode_hdr(
    pixels: &[u8],
    width: u32,
    height: u32,
    samples: HdrSamples,
    primaries: Option<&CustomPrimaries>,
    stop: &dyn Stop,
) -> crate::Result<Vec<u8>> {
    encode_hdr_with_limits(pixels, width, height, samples, primaries, 0, None, stop)
}

pub(crate) fn custom_primaries(format: &zenpixels::PixelFormat) -> Option<&CustomPrimaries> {
    match format.color() {
        zenpixels::ColorSpace::RgbCustom { primaries, .. } => Some(primaries),
        _ => None,
    }
}

#[derive(Default)]
pub(crate) struct EncodeScratch {
    scanline: Vec<u8>,
    use_rle: bool,
    rgb8: Option<Box<[u32; 256]>>,
}

impl EncodeScratch {
    pub(crate) fn estimated_heap_bytes(width: usize, height: usize, samples: HdrSamples) -> usize {
        let scanline = width.saturating_mul(4);
        let table = if width.saturating_mul(height) >= 128
            && matches!(samples, HdrSamples::LinearU8 | HdrSamples::SrgbU8)
        {
            core::mem::size_of::<[u32; 256]>()
        } else {
            0
        };
        scanline.saturating_add(table)
    }

    pub(crate) fn heap_bytes(&self) -> usize {
        let table = if self.rgb8.is_some() {
            core::mem::size_of::<[u32; 256]>()
        } else {
            0
        };
        self.scanline.capacity().saturating_add(table)
    }

    pub(crate) fn new(width: usize, height: usize, samples: HdrSamples) -> crate::Result<Self> {
        let stride = width
            .checked_mul(4)
            .ok_or_else(|| at!(BitmapError::OutOfMemory("HDR scanline size".into())))?;
        let mut scanline = Vec::new();
        scanline
            .try_reserve_exact(stride)
            .map_err(|_| at!(BitmapError::OutOfMemory("HDR scanline allocation".into())))?;
        scanline.resize(stride, 0);
        // For small images direct conversion takes less time than building a table.
        let rgb8 = if width.saturating_mul(height) >= 128 {
            match samples {
                HdrSamples::LinearF32 | HdrSamples::XyzF32 => None,
                HdrSamples::LinearU8 => Some(rgb8_table(|v| f32::from(v) / 255.0)),
                HdrSamples::SrgbU8 => Some(rgb8_table(srgb_u8_to_linear)),
            }
        } else {
            None
        };
        Ok(Self {
            scanline,
            rgb8,
            use_rle: (8..=0x7fff).contains(&width),
        })
    }
}

/// RGBE exponents for nonzero linearized byte samples span 117 through 129.
/// Truncating to a fixed-point value at the largest scale, 2^19, preserves
/// the mantissa for every smaller scale after an integer right shift.
const MIN_RGB8_EXPONENT: u32 = 117;
const RGB8_FRACTION_BITS: u32 = 136 - MIN_RGB8_EXPONENT;
const RGB8_VALUE_BITS: u32 = RGB8_FRACTION_BITS + 1;

fn rgb8_table(linearize: impl Fn(u8) -> f32) -> Box<[u32; 256]> {
    let mut table = Box::new([0; 256]);
    for code in 1..=u8::MAX {
        let value = (linearize(code) * ((1u32 << RGB8_FRACTION_BITS) as f32)) as u32;
        let exponent = MIN_RGB8_EXPONENT + value.ilog2() - 7;
        table[code as usize] = (exponent << RGB8_VALUE_BITS) | value;
    }
    table
}

fn rgb8_to_rgbe(pixel: [u8; 3], table: &[u32; 256]) -> [u8; 4] {
    let [r, g, b] = pixel.map(|code| table[code as usize]);
    let exponent = r.max(g).max(b) >> RGB8_VALUE_BITS;
    // The shift is at most 12 for a nonblack pixel, so the packed exponent
    // stays above the low eight bits. Black has zero mantissas for any shift.
    let shift = exponent.wrapping_sub(MIN_RGB8_EXPONENT);
    let [r, g, b] = [r, g, b].map(|v| v.wrapping_shr(shift) as u8);
    [r, g, b, exponent as u8]
}

/// Append rows to `out`, reusing the scanline and conversion table across strips.
/// When `max_out` is `Some(max)`, checks the exact byte length of each row
/// before reserving and uses exact reservation so `out.capacity()` never exceeds `max`.
#[allow(clippy::too_many_arguments)]
fn write_hdr_rows_with_scratch(
    pixels: &[u8],
    w: usize,
    h: usize,
    samples: HdrSamples,
    scratch: &mut EncodeScratch,
    out: &mut Vec<u8>,
    max_out: Option<usize>,
    stop: &dyn Stop,
) -> crate::Result<()> {
    let reserve_bounded = |out: &mut Vec<u8>, add: usize| -> crate::Result<()> {
        if let Some(max) = max_out {
            let new_len = out.len().checked_add(add).ok_or_else(|| {
                at!(BitmapError::LimitExceeded(alloc::format!(
                    "HDR output exceeds memory limit {max}"
                )))
            })?;
            if new_len > max {
                return Err(at!(BitmapError::LimitExceeded(alloc::format!(
                    "HDR encode memory {new_len} bytes exceeds memory limit {max}"
                ))));
            }
            if out.capacity() < new_len {
                out.try_reserve_exact(add)
                    .map_err(|_| at!(BitmapError::OutOfMemory("HDR output".into())))?;
            }
        }
        Ok(())
    };
    let use_rle = scratch.use_rle;
    let rgbe_scanline = &mut scratch.scanline;
    let mut previous_encoded = 0..0;
    for row in 0..h {
        if row % 16 == 0 {
            stop.check().map_err(|r| at!(BitmapError::from(r)))?;
        }

        let stride = w * samples.bytes_per_pixel();
        let row_start = row * stride;
        let row = &pixels[row_start..row_start + stride];
        // Equal source rows have the same RGBE bytes and packet boundaries.
        if row_start != 0 && row == &pixels[row_start - stride..row_start] {
            reserve_bounded(out, previous_encoded.len())?;
            out.extend_from_within(previous_encoded.clone());
            continue;
        }

        let output_start = out.len();
        match (samples, &scratch.rgb8) {
            (HdrSamples::LinearF32 | HdrSamples::XyzF32, _) => {
                float_row_to_rgbe(row.as_chunks::<12>().0, rgbe_scanline, use_rle);
            }
            (_, Some(table)) => {
                rgb8_row_to_rgbe(row.as_chunks::<3>().0, rgbe_scanline, use_rle, table);
            }
            (HdrSamples::LinearU8, None) => {
                row_to_rgbe(row.as_chunks::<3>().0, rgbe_scanline, use_rle, |pixel| {
                    let [r, g, b] = pixel.map(|v| f32::from(v) / 255.0);
                    f32_to_rgbe(r, g, b)
                });
            }
            (HdrSamples::SrgbU8, None) => {
                row_to_rgbe(row.as_chunks::<3>().0, rgbe_scanline, use_rle, |pixel| {
                    let [r, g, b] = pixel.map(srgb_u8_to_linear);
                    f32_to_rgbe(r, g, b)
                });
            }
        }

        // Write new-style RLE if width is in the valid range
        if use_rle {
            if max_out.is_some() {
                let mut rle_len = 4usize;
                for channel in rgbe_scanline.chunks_exact(w) {
                    rle_len = rle_len.saturating_add(rle_encoded_channel_len(channel));
                }
                reserve_bounded(out, rle_len)?;
            }
            // Marker: [2, 2, width_hi, width_lo]
            out.push(2);
            out.push(2);
            out.push((w >> 8) as u8);
            out.push((w & 0xFF) as u8);

            // Encode each channel separately
            for channel in rgbe_scanline.chunks_exact(w) {
                rle_encode_channel(channel, out);
            }
        } else {
            // Flat RGBE (width < 8 or > 32767)
            reserve_bounded(out, rgbe_scanline.len())?;
            out.extend_from_slice(rgbe_scanline);
        }
        previous_encoded = output_start..out.len();
    }

    Ok(())
}

#[cfg_attr(feature = "simd", archmage::attune(dispatch))]
fn rgb8_row_to_rgbe(pixels: &[[u8; 3]], dst: &mut [u8], planar: bool, table: &[u32; 256]) {
    row_to_rgbe(pixels, dst, planar, |pixel| rgb8_to_rgbe(pixel, table));
}

#[cfg_attr(feature = "simd", archmage::attune(dispatch))]
fn float_row_to_rgbe(pixels: &[[u8; 12]], dst: &mut [u8], planar: bool) {
    row_to_rgbe(pixels, dst, planar, |pixel| {
        let [r, g, b] = bytemuck::cast::<_, [f32; 3]>(pixel);
        f32_to_rgbe(r, g, b)
    });
}

fn row_to_rgbe<P: Copy>(
    pixels: &[P],
    dst: &mut [u8],
    planar: bool,
    convert: impl Fn(P) -> [u8; 4],
) {
    if planar {
        let (r, rest) = dst.split_at_mut(pixels.len());
        let (g, rest) = rest.split_at_mut(pixels.len());
        let (b, e) = rest.split_at_mut(pixels.len());
        for (((r, g), (b, e)), &pixel) in r.iter_mut().zip(g).zip(b.iter_mut().zip(e)).zip(pixels) {
            [*r, *g, *b, *e] = convert(pixel);
        }
    } else {
        for (rgbe, &pixel) in dst.as_chunks_mut::<4>().0.iter_mut().zip(pixels) {
            *rgbe = convert(pixel);
        }
    }
}

/// Append `rows` packed rows of `pixels` (`width` wide) to `out` without a
/// header, reusing scratch across strips so steady-state streaming
/// makes zero heap allocations.
#[cfg(feature = "zencodec")]
#[allow(clippy::too_many_arguments)]
pub(crate) fn append_rows_with_scratch(
    pixels: &[u8],
    width: u32,
    rows: u32,
    samples: HdrSamples,
    scratch: &mut EncodeScratch,
    out: &mut Vec<u8>,
    max_out: Option<usize>,
    stop: &dyn Stop,
) -> crate::Result<()> {
    let (w, h) = (width as usize, rows as usize);
    let expected = w
        .checked_mul(h)
        .and_then(|wh| wh.checked_mul(samples.bytes_per_pixel()))
        .ok_or_else(|| {
            at!(BitmapError::DimensionsTooLarge {
                width,
                height: rows
            })
        })?;
    if pixels.len() < expected {
        return Err(at!(BitmapError::BufferTooSmall {
            needed: expected,
            actual: pixels.len(),
        }));
    }
    write_hdr_rows_with_scratch(pixels, w, h, samples, scratch, out, max_out, stop)
}

/// Convert 3×f32 linear RGB to RGBE (4 bytes).
fn f32_to_rgbe(r: f32, g: f32, b: f32) -> [u8; 4] {
    let max = r.max(g).max(b);
    if max < 1e-32 {
        return [0, 0, 0, 0];
    }
    // Extract exponent from IEEE 754 bits.
    // For a normal f32: bits = sign(1) | exponent(8) | mantissa(23)
    // Biased exponent = (bits >> 23) & 0xFF
    // True exponent = biased - 127, and the value is in [1.0, 2.0) * 2^true_exp
    // frexp returns mantissa in [0.5, 1.0), so its exponent = true_exp + 1
    let bits = max.to_bits();
    let biased_exp = ((bits >> 23) & 0xFF) as i32;

    // frexp exponent: for normal floats, this is (biased_exp - 127 + 1) = biased_exp - 126
    let raw_exp = biased_exp - 126;

    // scale = 256 / 2^raw_exp = 2^(8 - raw_exp)
    // In IEEE 754: exponent field = (8 - raw_exp + 127) = 135 - raw_exp
    let scale_exp = 135i32 - raw_exp;

    // Clamp to valid IEEE 754 exponent range [1, 254] (avoid denormals and inf)
    if !(1..=254).contains(&scale_exp) {
        // Value is either too large or too small to represent in RGBE
        if scale_exp < 1 {
            // Very large value — clamp to max representable
            return [255, 255, 255, 255];
        }
        // Very small value
        return [0, 0, 0, 0];
    }

    let scale = f32::from_bits((scale_exp as u32) << 23);
    let re = (r * scale) as u8;
    let ge = (g * scale) as u8;
    let be = (b * scale) as u8;
    let e = (raw_exp + 128) as u8;
    [re, ge, be, e]
}

/// RLE-encode one channel of a scanline and append to `out`.
///
/// Uses the new-style Radiance RLE:
/// - Runs of identical values: [128 + count, value] (count in 3..=127)
/// - Literal sequences: [count, val1, val2, ...] (count in 1..=127)
fn rle_encoded_channel_len(mut channel: &[u8]) -> usize {
    let mut len = 0usize;
    while let Some(&value) = channel.first() {
        let limit = channel.len().min(127);
        let encoded = if channel
            .first_chunk::<3>()
            .is_some_and(|&[a, b, c]| (a == b) & (b == c))
        {
            let run_len = 3 + equal_prefix(&channel[3..limit], value);
            len += 2;
            run_len
        } else {
            let probe_end = channel.len().min(limit + 2);
            let literal_len = first_run(&channel[1..probe_end]).map_or(limit, |offset| 1 + offset);
            len += 1 + literal_len;
            literal_len
        };
        channel = &channel[encoded..];
    }
    len
}

fn rle_encode_channel(mut channel: &[u8], out: &mut Vec<u8>) {
    while let Some(&value) = channel.first() {
        let limit = channel.len().min(127);
        let encoded = if channel
            .first_chunk::<3>()
            .is_some_and(|&[a, b, c]| (a == b) & (b == c))
        {
            let run_len = 3 + equal_prefix(&channel[3..limit], value);
            out.extend_from_slice(&[128 + run_len as u8, value]);
            run_len
        } else {
            let probe_end = channel.len().min(limit + 2);
            let literal_len = first_run(&channel[1..probe_end]).map_or(limit, |offset| 1 + offset);
            out.push(literal_len as u8);
            out.extend_from_slice(&channel[..literal_len]);
            literal_len
        };
        channel = &channel[encoded..];
    }
}

fn equal_prefix(bytes: &[u8], value: u8) -> usize {
    let value_word = u64::from_le_bytes([value; 8]);
    let (words, tail) = bytes.as_chunks::<8>();
    for (i, &word) in words.iter().enumerate() {
        let differences = u64::from_le_bytes(word) ^ value_word;
        if differences != 0 {
            return i * 8 + differences.trailing_zeros() as usize / 8;
        }
    }
    words.len() * 8 + tail.iter().take_while(|&&b| b == value).count()
}

fn first_run(mut bytes: &[u8]) -> Option<usize> {
    let mut offset = 0;
    while let Some(block) = bytes.first_chunk::<10>() {
        let words =
            [0, 1, 2].map(|start| u64::from_le_bytes(*block[start..].first_chunk::<8>().unwrap()));
        let different = (words[0] ^ words[1]) | (words[1] ^ words[2]);
        // Set each lane's high bit when any bit in that byte differs.
        const LOW: u64 = 0x7f7f_7f7f_7f7f_7f7f;
        let matches = !((different & LOW).wrapping_add(LOW) | different) & !LOW;
        if matches != 0 {
            return Some(offset + matches.trailing_zeros() as usize / 8);
        }
        bytes = &bytes[8..];
        offset += 8;
    }
    bytes
        .windows(3)
        .position(|w| w[0] == w[1] && w[1] == w[2])
        .map(|i| offset + i)
}

/// Choose the storage for Radiance scanlines.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[non_exhaustive]
pub enum HdrCompression {
    /// Use scanline RLE for widths 8 through 32767, and flat storage otherwise.
    #[default]
    Auto,
    /// Write each RGBE or XYZE quad directly.
    Flat,
    /// Require Radiance per-channel scanline RLE.
    RunLength,
}

/// What to do when a finite nonnegative sample falls between Radiance codes.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[non_exhaustive]
pub enum HdrSamplePolicy {
    /// Reject samples that would change after RGBE or XYZE round-trip.
    #[default]
    Exact,
    /// Allow the quantization inherent in the shared-exponent representation.
    /// Negative values, non-finite values and overflow are still errors.
    Quantize,
}

/// Explicit Radiance file order and common header records.
#[derive(Clone, Copy, Debug)]
pub struct HdrWriteOptions<'a> {
    compression: HdrCompression,
    samples: HdrSamplePolicy,
    column_major: bool,
    reverse_x: bool,
    reverse_y: bool,
    view: Option<&'a str>,
    aspect: Option<f32>,
    exposure: f32,
    color_correction: [f32; 3],
    xyze_rgb_primaries: Option<CustomPrimaries>,
}

impl Default for HdrWriteOptions<'_> {
    fn default() -> Self {
        Self::new()
    }
}

impl<'a> HdrWriteOptions<'a> {
    /// Standard top-down row order with automatic compression.
    pub const fn new() -> Self {
        Self {
            compression: HdrCompression::Auto,
            samples: HdrSamplePolicy::Exact,
            column_major: false,
            reverse_x: false,
            reverse_y: false,
            view: None,
            aspect: None,
            exposure: 1.0,
            color_correction: [1.0; 3],
            xyze_rgb_primaries: None,
        }
    }
    /// Select flat or RLE file storage.
    pub const fn with_compression(mut self, compression: HdrCompression) -> Self {
        self.compression = compression;
        self
    }
    /// Select whether to allow shared-exponent quantization.
    pub const fn with_sample_policy(mut self, samples: HdrSamplePolicy) -> Self {
        self.samples = samples;
        self
    }
    /// Store columns as scanlines. Source coordinates remain top-left.
    pub const fn with_column_major(mut self, column_major: bool) -> Self {
        self.column_major = column_major;
        self
    }
    /// Reverse file order along the horizontal axis.
    pub const fn with_reverse_x(mut self, reverse: bool) -> Self {
        self.reverse_x = reverse;
        self
    }
    /// Reverse file order along the vertical axis.
    pub const fn with_reverse_y(mut self, reverse: bool) -> Self {
        self.reverse_y = reverse;
        self
    }
    /// Include a single `VIEW` record.
    pub const fn with_view(mut self, view: &'a str) -> Self {
        self.view = Some(view);
        self
    }
    /// Include a positive finite `PIXASPECT` ratio.
    pub const fn with_pixel_aspect_ratio(mut self, ratio: f32) -> Self {
        self.aspect = Some(ratio);
        self
    }
    /// Apply a positive finite exposure to stored float samples.
    pub const fn with_exposure(mut self, exposure: f32) -> Self {
        self.exposure = exposure;
        self
    }
    /// Apply RGB correction factors before storing the float samples.
    pub const fn with_color_correction(mut self, factors: [f32; 3]) -> Self {
        self.color_correction = factors;
        self
    }
    /// Supply and record the RGB coordinate frame for an XYZE correction.
    pub const fn with_xyze_rgb_primaries(mut self, primaries: CustomPrimaries) -> Self {
        self.xyze_rgb_primaries = Some(primaries);
        self
    }
}

pub(crate) fn encode_view_with_limits(
    pixels: zenpixels::PixelView<'_>,
    options: HdrWriteOptions<'_>,
    limits: Option<&crate::Limits>,
    stop: &dyn Stop,
) -> crate::Result<Vec<u8>> {
    use zenpixels::{AlphaMode, ColorSpace, PixelFormat, SampleLayout, SignalRange, Transfer};

    let format = pixels.format();
    let samples = if format == &PixelLayout::XYZF32_RADIANCE {
        HdrSamples::XyzF32
    } else if format == &PixelFormat::RGBF32_LINEAR
        || (format.layout() == SampleLayout::RGBF32
            && matches!(
                format.color(),
                ColorSpace::RgbCustom {
                    transfer: Transfer::Linear,
                    range: SignalRange::Full,
                    alpha: AlphaMode::None,
                    diffuse_white: None,
                    ..
                }
            ))
    {
        HdrSamples::LinearF32
    } else if format.layout() == SampleLayout::RGB8 && format.color() == &ColorSpace::LINEAR_SRGB {
        HdrSamples::LinearU8
    } else if format == &PixelFormat::RGB8_SRGB {
        HdrSamples::SrgbU8
    } else {
        return Err(at!(BitmapError::UnsupportedVariant(
            UnsupportedKind::Feature,
            "unsupported Radiance color or sample layout".into()
        )));
    };
    encode_view_samples(pixels, samples, options, limits, stop)
}

/// The exponent field is one byte. Values at or above 2^127 would overflow it.
fn validate_rgbe_range(value: [f32; 3]) -> crate::Result<()> {
    const EXCLUSIVE_MAX: f32 = f32::from_bits(254 << 23);
    if value.iter().all(|v| (0.0..EXCLUSIVE_MAX).contains(v)) {
        Ok(())
    } else {
        Err(at!(BitmapError::Unrepresentable(
            "Radiance requires finite nonnegative samples below 2^127"
        )))
    }
}

fn rgbe_readback([r, g, b]: [f32; 3]) -> [f32; 3] {
    let [r, g, b, e] = f32_to_rgbe(r, g, b);
    let (r, g, b) = super::decode::rgbe_to_f32(r, g, b, e);
    [r, g, b]
}

fn validate_sample_readback(original: [f32; 3], decoded: [f32; 3]) -> crate::Result<()> {
    if !decoded.iter().all(|v| v.is_finite()) {
        return Err(at!(BitmapError::Unrepresentable(
            "Radiance readback overflows after color or exposure correction"
        )));
    }
    if original.map(f32::to_bits) != decoded.map(f32::to_bits) {
        return Err(at!(BitmapError::Unrepresentable(
            "Radiance shared-exponent quantization changes this sample"
        )));
    }
    Ok(())
}

fn unpack_rgb(pixel: &[u8], samples: HdrSamples) -> [f32; 3] {
    match samples {
        HdrSamples::LinearF32 | HdrSamples::XyzF32 => {
            let words = pixel.as_chunks::<4>().0;
            core::array::from_fn(|i| f32::from_ne_bytes(words[i]))
        }
        HdrSamples::LinearU8 => core::array::from_fn(|i| f32::from(pixel[i]) / 255.0),
        HdrSamples::SrgbU8 => core::array::from_fn(|i| srgb_u8_to_linear(pixel[i])),
    }
}

#[cfg(feature = "zencodec")]
pub(crate) fn validate_packed_samples(
    pixels: &[u8],
    samples: HdrSamples,
    policy: HdrSamplePolicy,
    stop: &dyn Stop,
) -> crate::Result<()> {
    let size = samples.bytes_per_pixel();
    if size == 3 && policy == HdrSamplePolicy::Quantize {
        return Ok(());
    }
    for block in pixels.chunks(4096 * size) {
        stop.check()
            .map_err(|reason| at!(BitmapError::from(reason)))?;
        for pixel in block.chunks_exact(size) {
            let value = unpack_rgb(pixel, samples);
            validate_rgbe_range(value)?;
            if policy == HdrSamplePolicy::Exact {
                validate_sample_readback(value, rgbe_readback(value))?;
            }
        }
    }
    Ok(())
}

#[cfg(feature = "zencodec")]
pub(crate) fn validate_write_options(
    width: u32,
    height: u32,
    samples: HdrSamples,
    options: HdrWriteOptions<'_>,
) -> crate::Result<()> {
    if width == 0 || height == 0 {
        return Err(at!(BitmapError::DimensionsTooLarge { width, height }));
    }
    let invalid = |message: &'static str| at!(BitmapError::InvalidHeader(message.into()));
    let corrections = options
        .color_correction
        .map(|factor| factor * options.exposure);
    if corrections
        .iter()
        .any(|&factor| !factor.is_finite() || factor <= 0.0)
        || options.exposure <= 0.0
        || options.color_correction.iter().any(|&factor| factor <= 0.0)
        || options
            .aspect
            .is_some_and(|value| !value.is_finite() || value <= 0.0)
        || options
            .view
            .is_some_and(|view| view.bytes().any(|byte| matches!(byte, b'\r' | b'\n' | 0)))
    {
        return Err(invalid("invalid Radiance header record"));
    }
    let adjusted = options.exposure != 1.0 || options.color_correction != [1.0; 3];
    if adjusted && samples.bytes_per_pixel() != 12 {
        return Err(invalid(
            "Radiance exposure and color correction require float samples",
        ));
    }
    if samples == HdrSamples::XyzF32 && options.color_correction != [1.0; 3] {
        let primaries = options
            .xyze_rgb_primaries
            .ok_or_else(|| invalid("XYZE COLORCORR requires the original RGB primaries"))?;
        let factors = options
            .color_correction
            .map(|factor| f64::from(factor) * f64::from(options.exposure));
        let _ = super::decode::xyz_correction(primaries, factors)?;
    }
    let line_len = if options.column_major { height } else { width };
    if options.compression == HdrCompression::RunLength && !(8..=0x7fff).contains(&line_len) {
        return Err(invalid(
            "Radiance scanline RLE requires lengths 8 through 32767",
        ));
    }
    Ok(())
}

fn encode_view_samples(
    pixels: zenpixels::PixelView<'_>,
    samples: HdrSamples,
    options: HdrWriteOptions<'_>,
    limits: Option<&crate::Limits>,
    stop: &dyn Stop,
) -> crate::Result<Vec<u8>> {
    let (width, height) = (pixels.width(), pixels.height());
    if width == 0 || height == 0 {
        return Err(at!(BitmapError::DimensionsTooLarge { width, height }));
    }
    let invalid = |message: &'static str| at!(BitmapError::InvalidHeader(message.into()));
    let corrections = options
        .color_correction
        .map(|factor| factor * options.exposure);
    if corrections
        .iter()
        .any(|&factor| !factor.is_finite() || factor <= 0.0)
        || options.exposure <= 0.0
        || options.color_correction.iter().any(|&factor| factor <= 0.0)
        || options
            .aspect
            .is_some_and(|value| !value.is_finite() || value <= 0.0)
        || options
            .view
            .is_some_and(|view| view.bytes().any(|byte| matches!(byte, b'\r' | b'\n' | 0)))
    {
        return Err(invalid("invalid Radiance header record"));
    }
    let adjusted = options.exposure != 1.0 || options.color_correction != [1.0; 3];
    if adjusted && samples.bytes_per_pixel() != 12 {
        return Err(invalid(
            "Radiance exposure and color correction require float samples",
        ));
    }
    let format_f32_stack = |val: f32| -> crate::Result<StackText<64>> {
        use core::fmt::Write as _;
        let mut s = StackText::<64>::new();
        write!(&mut s, "{val}").map_err(|_| invalid("invalid Radiance header record"))?;
        Ok(s)
    };
    let exposure_header = if options.exposure != 1.0 {
        Some(format_f32_stack(options.exposure)?)
    } else {
        None
    };
    let color_corr_header = if options.color_correction != [1.0; 3] {
        let [r, g, b] = options.color_correction;
        Some([
            format_f32_stack(r)?,
            format_f32_stack(g)?,
            format_f32_stack(b)?,
        ])
    } else {
        None
    };
    let decoded_exposure = match exposure_header.as_ref() {
        Some(text) => text
            .as_str()
            .parse::<f64>()
            .ok()
            .filter(|&v| v.is_finite() && v > 0.0)
            .ok_or_else(|| invalid("invalid Radiance header record"))?,
        None => 1.0,
    };
    let decoded_color_corr = match color_corr_header.as_ref() {
        Some(texts) => {
            let mut parsed = [1.0_f64; 3];
            for (dst, text) in parsed.iter_mut().zip(texts.iter()) {
                *dst = text
                    .as_str()
                    .parse::<f64>()
                    .ok()
                    .filter(|&v| v.is_finite() && v > 0.0)
                    .ok_or_else(|| invalid("invalid Radiance header record"))?;
            }
            parsed
        }
        None => [1.0_f64; 3],
    };
    // Match the decoder's f64 component correction parsed from the emitted
    // header decimals, including XYZE correction in the declared RGB basis.
    let factors = decoded_color_corr.map(|factor| factor * decoded_exposure);
    if factors
        .iter()
        .any(|&factor| !factor.is_finite() || factor <= 0.0)
    {
        return Err(invalid("invalid Radiance header record"));
    }
    let xyz_matrix = if samples == HdrSamples::XyzF32 && options.color_correction != [1.0; 3] {
        let primaries = options
            .xyze_rgb_primaries
            .ok_or_else(|| invalid("XYZE COLORCORR requires the original RGB primaries"))?;
        Some(super::decode::xyz_correction(primaries, factors)?)
    } else {
        None
    };
    let xyz_readback = if xyz_matrix.is_some() {
        Some(super::decode::xyz_correction(
            options.xyze_rgb_primaries.expect("checked above"),
            factors.map(f64::recip),
        )?)
    } else {
        None
    };
    let (line_len, line_count) = if options.column_major {
        (height, width)
    } else {
        (width, height)
    };
    let can_rle = (8..=0x7fff).contains(&line_len);
    let rle = match options.compression {
        HdrCompression::Auto => can_rle,
        HdrCompression::Flat => false,
        HdrCompression::RunLength if can_rle => true,
        HdrCompression::RunLength => {
            return Err(invalid(
                "Radiance scanline RLE requires lengths 8 through 32767",
            ));
        }
    };
    stop.check()
        .map_err(|reason| at!(BitmapError::from(reason)))?;
    let bpp = samples.bytes_per_pixel();
    let line_bytes = (line_len as usize)
        .checked_mul(bpp)
        .ok_or_else(|| at!(BitmapError::DimensionsTooLarge { width, height }))?;
    let primaries = if samples == HdrSamples::XyzF32 {
        options.xyze_rgb_primaries.as_ref()
    } else {
        custom_primaries(pixels.format())
    };
    let write_full_header = |dst: &mut dyn core::fmt::Write| {
        write_color_header_to(&mut &mut *dst, samples, primaries);
        if let Some(view) = options.view {
            let _ = core::fmt::write(dst, format_args!("VIEW={view}\n"));
        }
        if let Some(ratio) = options.aspect {
            let _ = core::fmt::write(dst, format_args!("PIXASPECT={ratio}\n"));
        }
        if let Some(exposure) = &exposure_header {
            let _ = core::fmt::write(dst, format_args!("EXPOSURE={}\n", exposure.as_str()));
        }
        if let Some([r, g, b]) = &color_corr_header {
            let _ = core::fmt::write(
                dst,
                format_args!("COLORCORR={} {} {}\n", r.as_str(), g.as_str(), b.as_str()),
            );
        }
        let x = if options.reverse_x { '-' } else { '+' };
        let y = if options.reverse_y { '+' } else { '-' };
        if options.column_major {
            let _ = core::fmt::write(dst, format_args!("\n{x}X {width} {y}Y {height}\n"));
        } else {
            let _ = core::fmt::write(dst, format_args!("\n{y}Y {height} {x}X {width}\n"));
        }
    };
    let mut counter = ByteCounter(0);
    write_full_header(&mut counter);
    let hdr_len = counter.0;
    let needs_line_buf = adjusted || options.column_major || options.reverse_x;
    let line_est = if needs_line_buf { line_bytes } else { 0 };
    let scratch_est =
        EncodeScratch::estimated_heap_bytes(line_len as usize, line_count as usize, samples);
    crate::limits::check_encode_memory(
        hdr_len.saturating_add(scratch_est).saturating_add(line_est),
        limits,
    )?;

    let mut scratch = EncodeScratch::new(line_len as usize, line_count as usize, samples)?;
    scratch.use_rle = rle;
    let mut line = Vec::new();
    if needs_line_buf {
        line.try_reserve_exact(line_bytes).map_err(|_| {
            at!(BitmapError::OutOfMemory(
                "Radiance file-order scanline".into()
            ))
        })?;
    }
    let max_out = if let Some(max) = limits.and_then(|l| l.max_memory_bytes) {
        let used = scratch.heap_bytes().saturating_add(line.capacity()) as u64;
        let Some(avail_u64) = max.checked_sub(used) else {
            return Err(at!(BitmapError::LimitExceeded(alloc::format!(
                "HDR encode memory {used} bytes exceeds memory limit {max}"
            ))));
        };
        let avail = usize::try_from(avail_u64).unwrap_or(usize::MAX);
        if hdr_len > avail {
            return Err(at!(BitmapError::LimitExceeded(alloc::format!(
                "HDR encode memory {} bytes exceeds memory limit {max}",
                used.saturating_add(hdr_len as u64)
            ))));
        }
        Some(avail)
    } else {
        None
    };
    let mut out = Vec::new();
    out.try_reserve_exact(hdr_len)
        .map_err(|_| at!(BitmapError::OutOfMemory("Radiance header".into())))?;
    write_full_header(&mut VecWriter(&mut out));
    let orient = |index, size, reverse| if reverse { size - 1 - index } else { index };
    let source = |major, minor| {
        let (x, y) = if options.column_major {
            (major, minor)
        } else {
            (minor, major)
        };
        let x = orient(x, width, options.reverse_x) as usize;
        let y = orient(y, height, options.reverse_y);
        &pixels.row(y)[x * bpp..(x + 1) * bpp]
    };
    for major in 0..line_count {
        stop.check()
            .map_err(|reason| at!(BitmapError::from(reason)))?;
        let row_data = if !adjusted && !options.column_major && !options.reverse_x {
            &pixels.row(orient(major, height, options.reverse_y))[..line_bytes]
        } else {
            line.clear();
            for minor in 0..line_len {
                let pixel = source(major, minor);
                if let Some(matrix) = xyz_matrix.as_ref() {
                    let words = pixel.as_chunks::<4>().0;
                    let input = core::array::from_fn(|i| f64::from(f32::from_ne_bytes(words[i])));
                    let values = super::decode::apply_xyz(matrix, input);
                    if values
                        .iter()
                        .any(|&value| !value.is_finite() || value < 0.0)
                    {
                        return Err(invalid(
                            "Radiance adjusted XYZ sample is outside the XYZE range",
                        ));
                    }
                    line.extend_from_slice(bytemuck::bytes_of(&values));
                } else if adjusted {
                    for (&word, factor) in pixel.as_chunks::<4>().0.iter().zip(corrections) {
                        let value = f32::from_ne_bytes(word) * factor;
                        if !value.is_finite() {
                            return Err(invalid("Radiance adjusted sample exceeds f32"));
                        }
                        line.extend_from_slice(&value.to_ne_bytes());
                    }
                } else {
                    line.extend_from_slice(pixel);
                }
            }
            &line
        };
        for (minor, pixel) in row_data.chunks_exact(bpp).enumerate() {
            if minor % 4096 == 0 {
                stop.check()
                    .map_err(|reason| at!(BitmapError::from(reason)))?;
            }
            let stored = unpack_rgb(pixel, samples);
            validate_rgbe_range(stored)?;
            if options.samples == HdrSamplePolicy::Exact || adjusted {
                let decoded = rgbe_readback(stored);
                let decoded = if let Some(matrix) = &xyz_readback {
                    super::decode::apply_xyz(matrix, decoded.map(f64::from))
                } else if adjusted {
                    core::array::from_fn(|i| (f64::from(decoded[i]) / factors[i]) as f32)
                } else {
                    decoded
                };
                if options.samples == HdrSamplePolicy::Exact {
                    let original = if adjusted {
                        unpack_rgb(source(major, minor as u32), samples)
                    } else {
                        stored
                    };
                    validate_sample_readback(original, decoded)?;
                } else if !decoded.iter().all(|v| v.is_finite()) {
                    return Err(at!(BitmapError::Unrepresentable(
                        "Radiance readback overflows after color or exposure correction"
                    )));
                }
            }
        }
        if max_out.is_none() {
            let wire_capacity = (line_len as usize)
                .checked_mul(8)
                .and_then(|n| n.checked_add(4))
                .ok_or_else(|| at!(BitmapError::DimensionsTooLarge { width, height }))?;
            out.try_reserve(wire_capacity)
                .map_err(|_| at!(BitmapError::OutOfMemory("Radiance output".into())))?;
        }
        write_hdr_rows_with_scratch(
            row_data,
            line_len as usize,
            1,
            samples,
            &mut scratch,
            &mut out,
            max_out,
            stop,
        )?;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f32_to_rgbe_zero() {
        assert_eq!(f32_to_rgbe(0.0, 0.0, 0.0), [0, 0, 0, 0]);
    }

    #[test]
    fn f32_to_rgbe_tiny() {
        assert_eq!(f32_to_rgbe(1e-40, 1e-40, 1e-40), [0, 0, 0, 0]);
    }

    #[test]
    fn f32_to_rgbe_roundtrip_unit() {
        // Encode 1.0, 0.5, 0.25 and verify decode is close
        let rgbe = f32_to_rgbe(1.0, 0.5, 0.25);
        let (r, g, b) = super::super::decode::rgbe_to_f32(rgbe[0], rgbe[1], rgbe[2], rgbe[3]);
        assert!((r - 1.0).abs() < 0.02, "r = {r}");
        assert!((g - 0.5).abs() < 0.02, "g = {g}");
        assert!((b - 0.25).abs() < 0.02, "b = {b}");
    }

    #[test]
    fn rgb8_table_matches_float_for_every_sample_and_pixel_maximum() {
        let check = |linearize: fn(u8) -> f32| {
            let table = rgb8_table(linearize);
            for max in 0..=255 {
                for value in 0..=max {
                    let pixel = [max, value, 0];
                    let [r, g, b] = pixel.map(linearize);
                    assert_eq!(rgb8_to_rgbe(pixel, &table), f32_to_rgbe(r, g, b));
                }
            }
        };
        check(|v| f32::from(v) / 255.0);
        check(srgb_u8_to_linear);
    }

    #[test]
    fn rle_encode_run() {
        // 5 identical values should produce [128+5, val]
        let mut out = Vec::new();
        rle_encode_channel(&[42; 5], &mut out);
        assert_eq!(out, &[128 + 5, 42]);
    }

    #[test]
    fn rle_encode_literals() {
        // 3 distinct values: [3, a, b, c]
        let mut out = Vec::new();
        rle_encode_channel(&[10, 20, 30], &mut out);
        // With only 3 distinct values, they'll be emitted as literals
        assert_eq!(out[0], 3); // literal count
        assert_eq!(&out[1..], &[10, 20, 30]);
    }

    #[test]
    fn rle_packet_boundaries_are_exact_at_every_run_offset() {
        for offset in 0..=257 {
            let mut channel: Vec<_> = [0, 127, 128, 255]
                .into_iter()
                .cycle()
                .take(offset)
                .collect();
            channel.extend([42; 130]);
            channel.extend([4, 4, 9]);

            let mut expected = Vec::new();
            for literal in channel[..offset].chunks(127) {
                expected.push(literal.len() as u8);
                expected.extend_from_slice(literal);
            }
            expected.extend([255, 42, 131, 42, 3, 4, 4, 9]);

            let mut actual = Vec::new();
            rle_encode_channel(&channel, &mut actual);
            assert_eq!(actual, expected, "run begins at {offset}");
        }
    }

    #[cfg(feature = "zencodec")]
    #[test]
    fn repeated_rows_match_individual_row_writes() {
        use enough::Unstoppable;

        for width in [7u32, 257] {
            let stride = width as usize * 3;
            let pixels: Vec<_> = [0, 0, 1, 1, 0, 0]
                .into_iter()
                .flat_map(|row| (0..stride).map(move |i| (i + row) as u8))
                .collect();
            let samples = HdrSamples::SrgbU8;
            let full = encode_hdr(&pixels, width, 6, samples, None, &Unstoppable).unwrap();
            let mut rows = Vec::new();
            write_header(&mut rows, width, 6, samples, None);
            let mut scratch = EncodeScratch::new(width as usize, 6, samples).unwrap();
            for row in pixels.chunks_exact(stride) {
                append_rows_with_scratch(
                    row,
                    width,
                    1,
                    samples,
                    &mut scratch,
                    &mut rows,
                    None,
                    &Unstoppable,
                )
                .unwrap();
            }
            assert_eq!(full, rows);
        }
    }
}
