//! PNM family: P5 (PGM), P6 (PPM), P7 (PAM), PFM.
//!
//! Credits: Implementation draws from [zune-ppm](https://github.com/etemesi254/zune-image)
//! by Caleb Etemesi (MIT/Apache-2.0/Zlib licensed).

pub(crate) mod decode;
pub(crate) mod encode;
pub(crate) mod pfm;
pub(crate) mod variants;

use crate::alloc_util::AllocPref;
use crate::decode::DecodeOutput;
use crate::error::BitmapError;
use crate::limits::{self, Limits};
use crate::pixel::PixelLayout;
use alloc::vec::Vec;
use enough::Stop;

/// Which PNM sub-format to use (internal).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PnmFormat {
    Pbm,
    Pgm,
    Ppm,
    Pam,
    Pfm,
}

/// The dimensions and sample encoding declared by a PAM header.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PamInfo {
    width: u32,
    height: u32,
    depth: u32,
    maxval: u16,
    tuple_type: alloc::string::String,
    raster_offset: usize,
}

impl PamInfo {
    /// Width of the PAM raster in pixels.
    pub fn width(&self) -> u32 {
        self.width
    }
    /// Height of the PAM raster in pixels.
    pub fn height(&self) -> u32 {
        self.height
    }
    /// Number of sample codes per pixel.
    pub fn depth(&self) -> u32 {
        self.depth
    }
    /// Largest valid sample code in the file.
    pub fn maxval(&self) -> u16 {
        self.maxval
    }
    /// Tuple type, joining repeated `TUPLTYPE` values with a space.
    pub fn tuple_type(&self) -> &str {
        &self.tuple_type
    }
    /// Byte offset of the raster from the start of this PAM image.
    pub fn raster_offset(&self) -> usize {
        self.raster_offset
    }
}

pub(crate) fn decode_pam_code_frame(
    data: &[u8],
    limits: Option<&Limits>,
    stop: &dyn Stop,
) -> crate::Result<(PamInfo, zenpixels::PixelBuf, usize)> {
    use whereat::at;
    use zenpixels::{
        AlphaMode, ChannelOrder, ColorSpace, PixelBuf, PixelFormat, SampleLayout, SampleType,
    };

    stop.check()
        .map_err(|reason| at!(BitmapError::from(reason)))?;
    let info = decode::parse_pam_info(data)?;
    let (width, height) = (info.width, info.height);
    limits::check_dimensions(width, height, limits)?;
    let (stored_width, channels) = if let Ok(channels) = u8::try_from(info.depth) {
        (width, channels)
    } else {
        let samples = width
            .checked_mul(info.depth)
            .ok_or_else(|| at!(BitmapError::DimensionsTooLarge { width, height }))?;
        (samples, 1)
    };
    let wide = info.maxval > 255;
    let sample = if wide {
        SampleType::U16
    } else {
        SampleType::U8
    };
    let layout = SampleLayout::new(sample, ChannelOrder::Generic(channels));
    let format = PixelFormat::new(layout, ColorSpace::untagged(channels, AlphaMode::None))
        .map_err(|error| at!(BitmapError::InvalidData(alloc::format!("{error}"))))?;
    let len = (stored_width as usize)
        .checked_mul(height as usize)
        .and_then(|n| n.checked_mul(layout.bytes_per_pixel()))
        .ok_or_else(|| at!(BitmapError::DimensionsTooLarge { width, height }))?;
    limits::check_output_size(len, limits)?;
    let source = data[info.raster_offset..]
        .get(..len)
        .ok_or_else(|| at!(BitmapError::UnexpectedEof))?;
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(len)
        .map_err(|_| at!(BitmapError::OutOfMemory("PAM samples".into())))?;
    let maxval = info.maxval;
    for block in source.chunks(16_384) {
        stop.check()
            .map_err(|reason| at!(BitmapError::from(reason)))?;
        if wide {
            for &word in block.as_chunks::<2>().0 {
                let value = u16::from_be_bytes(word);
                if value > maxval {
                    return Err(at!(BitmapError::InvalidData(
                        "PAM sample exceeds MAXVAL".into()
                    )));
                }
                bytes.extend_from_slice(&value.to_ne_bytes());
            }
        } else {
            if maxval < 255 && block.iter().any(|&value| u16::from(value) > maxval) {
                return Err(at!(BitmapError::InvalidData(
                    "PAM sample exceeds MAXVAL".into()
                )));
            }
            bytes.extend_from_slice(block);
        }
    }
    let pixels = PixelBuf::from_bytes(bytes, stored_width, height, format)
        .map_err(crate::decode::buffer_error)?;
    let consumed = info.raster_offset + len;
    Ok((info, pixels, consumed))
}

pub(crate) fn encode_pam_codes(
    pixels: zenpixels::PixelView<'_>,
    row_depth: Option<u32>,
    maxval: u16,
    tuple_type: &str,
    stop: &dyn Stop,
) -> crate::Result<Vec<u8>> {
    use whereat::at;
    use zenpixels::{ChannelOrder, SampleType};

    let format = pixels.format();
    let ChannelOrder::Generic(depth) = format.order() else {
        return Err(at!(BitmapError::InvalidData(
            "PAM codes require generic channels".into()
        )));
    };
    if !format.packing().is_full() || !matches!(format.sample(), SampleType::U8 | SampleType::U16) {
        return Err(at!(BitmapError::InvalidData(
            "PAM codes require packed U8 or U16".into()
        )));
    }
    if maxval == 0
        || tuple_type
            .bytes()
            .any(|b| !matches!(b, b' '..=b'~' | b'\t'))
    {
        return Err(at!(BitmapError::InvalidHeader(
            "invalid PAM MAXVAL or tuple type".into()
        )));
    }
    let height = pixels.height();
    let (width, depth) = match row_depth {
        Some(tuple_depth)
            if depth == 1 && tuple_depth > 0 && pixels.width().is_multiple_of(tuple_depth) =>
        {
            (pixels.width() / tuple_depth, tuple_depth)
        }
        Some(_) => {
            return Err(at!(BitmapError::InvalidData(
                "PAM code rows require one channel and a whole number of tuples per row".into(),
            )));
        }
        None => (pixels.width(), u32::from(depth)),
    };
    if width == 0 || height == 0 || depth == 0 {
        return Err(at!(BitmapError::InvalidHeader(
            "PAM width, height, and depth must be nonzero".into()
        )));
    }
    let tuple_type = tuple_type.trim_ascii();
    let header =
        alloc::format!("P7\nWIDTH {width}\nHEIGHT {height}\nDEPTH {depth}\nMAXVAL {maxval}\n");
    let bytes_per_code = if maxval > 255 { 2 } else { 1 };
    let samples_per_row = (width as usize).checked_mul(depth as usize);
    let size = samples_per_row
        .and_then(|n| n.checked_mul(height as usize))
        .and_then(|n| n.checked_mul(bytes_per_code))
        .and_then(|n| n.checked_add(header.len()))
        .and_then(|n| n.checked_add(tuple_type.len()))
        .and_then(|n| n.checked_add(16))
        .ok_or_else(|| at!(BitmapError::DimensionsTooLarge { width, height }))?;
    stop.check()
        .map_err(|reason| at!(BitmapError::from(reason)))?;
    let mut out = Vec::new();
    out.try_reserve_exact(size)
        .map_err(|_| at!(BitmapError::OutOfMemory("PAM output".into())))?;
    out.extend_from_slice(header.as_bytes());
    if !tuple_type.is_empty() {
        out.extend_from_slice(b"TUPLTYPE ");
        out.extend_from_slice(tuple_type.as_bytes());
        out.push(b'\n');
    }
    out.extend_from_slice(b"ENDHDR\n");
    let stride = pixels.width() as usize * format.layout().bytes_per_pixel();
    for y in 0..height {
        for block in pixels.row(y)[..stride].chunks(16_384) {
            stop.check()
                .map_err(|reason| at!(BitmapError::from(reason)))?;
            if format.sample() == SampleType::U8 {
                for &code in block {
                    push_pam_code(&mut out, u16::from(code), maxval)?;
                }
            } else {
                for &code in block.as_chunks::<2>().0 {
                    push_pam_code(&mut out, u16::from_ne_bytes(code), maxval)?;
                }
            }
        }
    }
    Ok(out)
}

fn push_pam_code(out: &mut Vec<u8>, code: u16, maxval: u16) -> crate::Result<()> {
    if code > maxval {
        return Err(whereat::at!(BitmapError::InvalidData(
            "PAM sample exceeds MAXVAL".into()
        )));
    }
    if maxval > 255 {
        out.extend_from_slice(&code.to_be_bytes());
    } else {
        out.push(code as u8);
    }
    Ok(())
}

pub(crate) fn sample_format(
    layout: PixelLayout,
    transfer: variants::PnmTransfer,
) -> zenpixels::PixelFormat {
    let format = layout.default_format();
    if matches!(layout, PixelLayout::GrayF32 | PixelLayout::RgbF32) {
        format
    } else {
        format
            .with_transfer(transfer.transfer())
            .expect("integer grayscale or RGB transfer")
    }
}

/// Parsed PNM header (internal).
#[derive(Clone)]
pub(crate) struct PnmHeader {
    pub format: PnmFormat,
    pub width: u32,
    pub height: u32,
    pub maxval: u32,
    pub depth: u32,
    pub layout: PixelLayout,
    pub pfm_scale: f32,
    pub pfm_convention: pfm::PfmScaleConvention,
    pub data_offset: usize,
}

/// Decode PNM data (called from top-level decode functions).
///
/// Allocations use each call site's default fallibility (big output buffers
/// fallible, bounded scratch infallible). For the zencodec path that honors
/// [`AllocPreference`](zencodec::AllocPreference), call
/// [`decode_with_alloc_pref`].
pub(crate) fn decode<'a>(
    data: &'a [u8],
    limits: Option<&Limits>,
    stop: &dyn Stop,
) -> crate::Result<DecodeOutput<'a>> {
    decode_with_alloc_pref(data, limits, AllocPref::CodecDefault, stop)
}

/// Decode PNM data, honoring an explicit [`AllocPref`] at every allocation site.
///
/// `alloc_pref` overrides the per-site default fallibility:
/// [`Fallible`](AllocPref::Fallible) forces the graceful-OOM `try_reserve`
/// path everywhere, [`Infallible`](AllocPref::Infallible) forces the fast
/// `vec!` path, [`CodecDefault`](AllocPref::CodecDefault) keeps each site's own
/// default (identical behaviour to [`decode`]).
pub(crate) fn decode_with_alloc_pref<'a>(
    data: &'a [u8],
    limits: Option<&Limits>,
    alloc_pref: AllocPref,
    stop: &dyn Stop,
) -> crate::Result<DecodeOutput<'a>> {
    if data.len() < 3 {
        return Err(whereat::at!(BitmapError::UnexpectedEof));
    }

    // Verify magic bytes
    match &data[..2] {
        b"P1" | b"P2" | b"P3" | b"P4" | b"P5" | b"P6" | b"P7" | b"Pf" | b"PF" => {}
        _ => return Err(whereat::at!(BitmapError::UnrecognizedFormat)),
    }

    let header = decode::parse_header(data)?;
    decode_with_header(data, &header, limits, alloc_pref, stop)
}

pub(crate) fn decode_with_header<'a>(
    data: &'a [u8],
    header: &PnmHeader,
    limits: Option<&Limits>,
    alloc_pref: AllocPref,
    stop: &dyn Stop,
) -> crate::Result<DecodeOutput<'a>> {
    limits::check_dimensions(header.width, header.height, limits)?;

    stop.check()
        .map_err(|r| whereat::at!(BitmapError::from(r)))?;

    let pixel_data = data
        .get(header.data_offset..)
        .ok_or_else(|| whereat::at!(BitmapError::UnexpectedEof))?;

    let w = header.width as usize;
    let h = header.height as usize;
    let depth = header.depth as usize;

    match header.format {
        PnmFormat::Pbm => {
            // P1 (ASCII) or P4 (binary bit-packed)
            let is_ascii = data[1] == b'1';
            let out_bytes = w.checked_mul(h).ok_or_else(|| {
                whereat::at!(BitmapError::DimensionsTooLarge {
                    width: header.width,
                    height: header.height,
                })
            })?;
            limits::check_output_size(out_bytes, limits)?;
            let pixels = if is_ascii {
                decode::decode_ascii_pbm(pixel_data, header, alloc_pref, stop)?
            } else {
                decode::decode_p4_bitpacked(pixel_data, header, alloc_pref, stop)?
            };
            Ok(DecodeOutput::owned(
                pixels,
                header.width,
                header.height,
                PixelLayout::Gray8,
            ))
        }
        PnmFormat::Pfm => {
            let out_bytes = w
                .checked_mul(h)
                .and_then(|wh| wh.checked_mul(depth))
                .and_then(|whd| whd.checked_mul(4))
                .ok_or_else(|| {
                    whereat::at!(BitmapError::DimensionsTooLarge {
                        width: header.width,
                        height: header.height,
                    })
                })?;
            limits::check_output_size(out_bytes, limits)?;
            let pixels = decode::decode_pfm(pixel_data, header, alloc_pref, stop)?;
            Ok(DecodeOutput::owned(
                pixels,
                header.width,
                header.height,
                header.layout,
            ))
        }
        PnmFormat::Pgm | PnmFormat::Ppm => {
            let is_ascii = matches!(data[1], b'2' | b'3');
            if is_ascii {
                let out_bytes = w
                    .checked_mul(h)
                    .and_then(|wh| wh.checked_mul(header.layout.bytes_per_pixel()))
                    .ok_or_else(|| {
                        whereat::at!(BitmapError::DimensionsTooLarge {
                            width: header.width,
                            height: header.height,
                        })
                    })?;
                limits::check_output_size(out_bytes, limits)?;
                let pixels = decode::decode_ascii_samples(pixel_data, header, alloc_pref, stop)?;
                Ok(DecodeOutput::owned(
                    pixels,
                    header.width,
                    header.height,
                    header.layout,
                ))
            } else {
                // Binary P5/P6
                let is_16bit = header.maxval > 255;
                let src_bps = if is_16bit { 2 } else { 1 };
                let expected_src = w
                    .checked_mul(h)
                    .and_then(|wh| wh.checked_mul(depth))
                    .and_then(|whd| whd.checked_mul(src_bps))
                    .ok_or_else(|| {
                        whereat::at!(BitmapError::DimensionsTooLarge {
                            width: header.width,
                            height: header.height,
                        })
                    })?;

                if pixel_data.len() < expected_src {
                    return Err(whereat::at!(BitmapError::UnexpectedEof));
                }

                if !is_16bit && header.maxval == 255 {
                    Ok(DecodeOutput::borrowed(
                        &pixel_data[..expected_src],
                        header.width,
                        header.height,
                        header.layout,
                    ))
                } else {
                    let out_bytes = w
                        .checked_mul(h)
                        .and_then(|wh| wh.checked_mul(header.layout.bytes_per_pixel()))
                        .ok_or_else(|| {
                            whereat::at!(BitmapError::DimensionsTooLarge {
                                width: header.width,
                                height: header.height,
                            })
                        })?;
                    limits::check_output_size(out_bytes, limits)?;
                    let pixels = decode::decode_integer_transform(
                        pixel_data,
                        header,
                        expected_src,
                        alloc_pref,
                        stop,
                    )?;
                    Ok(DecodeOutput::owned(
                        pixels,
                        header.width,
                        header.height,
                        header.layout,
                    ))
                }
            }
        }
        PnmFormat::Pam => {
            // PAM (P7) is always binary
            let is_16bit = header.maxval > 255;
            let src_bps = if is_16bit { 2 } else { 1 };
            let expected_src = w
                .checked_mul(h)
                .and_then(|wh| wh.checked_mul(depth))
                .and_then(|whd| whd.checked_mul(src_bps))
                .ok_or_else(|| {
                    whereat::at!(BitmapError::DimensionsTooLarge {
                        width: header.width,
                        height: header.height,
                    })
                })?;
            if pixel_data.len() < expected_src {
                return Err(whereat::at!(BitmapError::UnexpectedEof));
            }
            if !is_16bit && header.maxval == 255 {
                Ok(DecodeOutput::borrowed(
                    &pixel_data[..expected_src],
                    header.width,
                    header.height,
                    header.layout,
                ))
            } else {
                let out_bytes = w
                    .checked_mul(h)
                    .and_then(|wh| wh.checked_mul(header.layout.bytes_per_pixel()))
                    .ok_or_else(|| {
                        whereat::at!(BitmapError::DimensionsTooLarge {
                            width: header.width,
                            height: header.height,
                        })
                    })?;
                limits::check_output_size(out_bytes, limits)?;
                let pixels = decode::decode_integer_transform(
                    pixel_data,
                    header,
                    expected_src,
                    alloc_pref,
                    stop,
                )?;
                Ok(DecodeOutput::owned(
                    pixels,
                    header.width,
                    header.height,
                    header.layout,
                ))
            }
        }
    }
}

/// Encode to PNM.
pub(crate) fn encode(
    pixels: &[u8],
    width: u32,
    height: u32,
    layout: PixelLayout,
    format: PnmFormat,
    stop: &dyn Stop,
) -> crate::Result<alloc::vec::Vec<u8>> {
    encode::encode_pnm(pixels, width, height, layout, format, stop)
}
