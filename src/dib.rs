//! Embedded JPEG and PNG payloads in Windows device-independent bitmaps.
//!
//! GDI accepts the bitmap information header and compressed payload separately.
//! For a file that includes the BMP file header, use [`crate::decode_bmp_raster`].

use alloc::vec::Vec;
use whereat::at;
use zenpixels::PixelBuf;

use crate::embedded::{append, bad_header, dimensions_match, le16, le32, stop_check};
use crate::limits::check_output_size;
use crate::{BitmapError, Limits, Result, Stop};

/// Compression identifier stored in the Windows bitmap information header.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum Compression {
    /// Windows BI_JPEG (4).
    Jpeg,
    /// Windows BI_PNG (5).
    Png,
}

impl Compression {
    fn from_code(code: u32) -> Result<Self> {
        match code {
            4 => Ok(Self::Jpeg),
            5 => Ok(Self::Png),
            _ => Err(bad_header("expected BI_JPEG or BI_PNG compression")),
        }
    }

    fn code(self) -> u32 {
        match self {
            Self::Jpeg => 4,
            Self::Png => 5,
        }
    }

    #[cfg(not(all(feature = "dib-png", feature = "dib-jpeg")))]
    fn disabled(self) -> crate::At<BitmapError> {
        at!(BitmapError::UnsupportedVariant(
            crate::UnsupportedKind::Feature,
            match self {
                Self::Jpeg => "enable the dib-jpeg feature for BI_JPEG",
                Self::Png => "enable the dib-png feature for BI_PNG",
            }
            .into()
        ))
    }

    fn dimensions(self, payload: &[u8], _stop: &dyn Stop) -> Result<(u32, u32)> {
        match self {
            #[cfg(feature = "dib-jpeg")]
            Self::Jpeg => jpeg::probe(payload, _stop).map(|header| header.dimensions),
            #[cfg(feature = "dib-png")]
            Self::Png => crate::embedded::png_dimensions(payload),
            #[cfg(not(all(feature = "dib-png", feature = "dib-jpeg")))]
            other => Err(other.disabled()),
        }
    }

    fn decode(
        self,
        payload: &[u8],
        expected: (u32, u32),
        limits: Option<&Limits>,
        stop: &dyn Stop,
    ) -> Result<PixelBuf> {
        match self {
            #[cfg(feature = "dib-jpeg")]
            Self::Jpeg => jpeg::decode(payload, expected, limits, stop),
            #[cfg(feature = "dib-png")]
            Self::Png => crate::embedded::decode_png(payload, expected, limits, stop),
            #[cfg(not(all(feature = "dib-png", feature = "dib-jpeg")))]
            other => Err(other.disabled()),
        }
    }
}

struct Header {
    compression: Compression,
    dimensions: (u32, u32),
    payload_len: usize,
}

impl Header {
    fn parse(data: &[u8]) -> Result<Self> {
        if data.len() < 40 {
            return Err(at!(BitmapError::UnexpectedEof));
        }
        let size = le32(data, 0) as usize;
        if !matches!(size, 40 | 108 | 124) {
            return Err(bad_header("invalid Windows compressed DIB header size"));
        }
        if size > data.len() {
            return Err(at!(BitmapError::UnexpectedEof));
        }
        let width = le32(data, 4) as i32;
        let height = le32(data, 8) as i32;
        if width <= 0 || height == 0 || le16(data, 12) != 1 || le16(data, 14) != 0 {
            return Err(bad_header(
                "invalid compressed DIB dimensions, planes or bit count",
            ));
        }
        // A conflicting outer color description cannot silently override the
        // compressed image's samples or be discarded.
        if size >= 108 && !matches!(le32(data, 56), 0x7352_4742 | 0x5769_6e20) {
            return Err(at!(BitmapError::UnsupportedVariant(
                crate::UnsupportedKind::Feature,
                "compressed DIB with a non-sRGB outer color description".into()
            )));
        }
        let payload_len = le32(data, 20) as usize;
        if payload_len == 0 {
            return Err(bad_header("missing compressed DIB payload size"));
        }
        Ok(Self {
            compression: Compression::from_code(le32(data, 16))?,
            dimensions: (width as u32, height.unsigned_abs()),
            payload_len,
        })
    }

    fn decode(&self, payload: &[u8], limits: Option<&Limits>, stop: &dyn Stop) -> Result<PixelBuf> {
        let payload = payload
            .get(..self.payload_len)
            .ok_or_else(|| at!(BitmapError::UnexpectedEof))?;
        self.compression
            .decode(payload, self.dimensions, limits, stop)
    }
}

/// Decode a compressed Windows bitmap supplied as a DIB header and a
/// separate JPEG or PNG buffer. The payload carries its own row order.
pub fn decode_dib(
    header: &[u8],
    payload: &[u8],
    limits: Option<&Limits>,
    stop: impl Stop,
) -> Result<PixelBuf> {
    stop_check(&stop)?;
    Header::parse(header)?.decode(payload, limits, &stop)
}

pub(crate) fn decode_embedded_bmp(
    data: &[u8],
    limits: Option<&Limits>,
    stop: &dyn Stop,
) -> Result<Option<PixelBuf>> {
    if data.len() >= 54
        && data.starts_with(b"BM")
        && matches!(le32(data, 14), 40 | 108 | 124)
        && matches!(le32(data, 30), 4 | 5)
        && !(le32(data, 14) == 40 && le32(data, 30) == 4 && le16(data, 28) == 24)
    {
        let header = Header::parse(&data[14..])?;
        let offset = le32(data, 10) as usize;
        if offset < 14 + le32(data, 14) as usize {
            return Err(bad_header("BMP payload overlaps the DIB header"));
        }
        let payload = data
            .get(offset..)
            .ok_or_else(|| at!(BitmapError::UnexpectedEof))?;
        return header.decode(payload, limits, stop).map(Some);
    }
    Ok(None)
}

/// Construct a 40-byte Windows bitmap information header for an encoded JPEG
/// or PNG. The caller passes the original encoded bytes to GDI unchanged.
/// This inspects the header and does not decode or re-encode the payload.
pub fn compressed_dib_header(
    compression: Compression,
    payload: &[u8],
    limits: Option<&Limits>,
    stop: impl Stop,
) -> Result<[u8; 40]> {
    stop_check(&stop)?;
    let (width, height) = compression.dimensions(payload, &stop)?;
    dimensions_match((width, height), (width, height), limits)?;
    let width = i32::try_from(width).map_err(|_| bad_header("DIB width exceeds i32"))?;
    let height = i32::try_from(height).map_err(|_| bad_header("DIB height exceeds i32"))?;
    let size = u32::try_from(payload.len()).map_err(|_| bad_header("DIB payload exceeds 4 GiB"))?;
    let mut header = [0; 40];
    header[..4].copy_from_slice(&40_u32.to_le_bytes());
    header[4..8].copy_from_slice(&width.to_le_bytes());
    header[8..12].copy_from_slice(&(-height).to_le_bytes());
    header[12..14].copy_from_slice(&1_u16.to_le_bytes());
    header[16..20].copy_from_slice(&compression.code().to_le_bytes());
    header[20..24].copy_from_slice(&size.to_le_bytes());
    Ok(header)
}

/// Wrap a JPEG or PNG payload in a Windows BMP file without re-encoding.
pub fn wrap_bmp(
    compression: Compression,
    payload: &[u8],
    limits: Option<&Limits>,
    stop: impl Stop,
) -> Result<Vec<u8>> {
    let header = compressed_dib_header(compression, payload, limits, stop)?;
    let mut file_header = [0; 14];
    let size = u32::try_from(payload.len())
        .ok()
        .and_then(|len| len.checked_add(54))
        .ok_or_else(|| bad_header("BMP file exceeds 4 GiB"))?;
    check_output_size(size as usize, limits)?;
    file_header[..2].copy_from_slice(b"BM");
    file_header[2..6].copy_from_slice(&size.to_le_bytes());
    file_header[10..].copy_from_slice(&54_u32.to_le_bytes());
    let mut output = Vec::new();
    append(&mut output, &file_header)?;
    append(&mut output, &header)?;
    append(&mut output, payload)?;
    Ok(output)
}

#[cfg(feature = "dib-jpeg")]
mod jpeg {
    use alloc::sync::Arc;
    use zenjpeg::decoder::{Decoder, IccPreserve, PreserveConfig, Strictness};
    use zenjpeg::decoder::{ErrorKind, PixelFormat as JpegFormat};
    use zenpixels::{AlphaMode, ColorSpace, PixelFormat, SampleLayout};

    use super::*;
    use crate::bmp::color::{icc_intent, validated_profile};
    use crate::decode::buffer_error;
    use crate::embedded::{bad_data, max_memory, max_pixels};

    pub(super) struct Header {
        pub(super) dimensions: (u32, u32),
        gray: bool,
        has_icc: bool,
    }

    pub(super) fn probe(payload: &[u8], stop: &dyn Stop) -> Result<Header> {
        use zenjpeg::container::MarkerKind;
        if !payload.starts_with(&[0xff, 0xd8]) {
            return Err(bad_header("expected JPEG signature"));
        }
        let mut has_icc = false;
        for marker in zenjpeg::container::iter(payload) {
            stop_check(stop)?;
            match marker.kind {
                MarkerKind::App(2) if marker.payload.starts_with(b"ICC_PROFILE\0") => {
                    has_icc = true;
                }
                MarkerKind::Sof(0 | 1 | 2 | 3 | 9 | 10) => {
                    let &[precision, h1, h2, w1, w2, components] = marker
                        .payload
                        .first_chunk()
                        .ok_or_else(|| at!(BitmapError::UnexpectedEof))?;
                    if precision != 8 || !matches!(components, 1 | 3) {
                        return Err(at!(BitmapError::UnsupportedVariant(
                            crate::UnsupportedKind::Feature,
                            "embedded JPEG requires 8-bit grayscale or RGB".into()
                        )));
                    }
                    let width = u32::from(u16::from_be_bytes([w1, w2]));
                    let height = u32::from(u16::from_be_bytes([h1, h2]));
                    return Ok(Header {
                        dimensions: (width, height),
                        gray: components == 1,
                        has_icc,
                    });
                }
                MarkerKind::Sof(_) => {
                    return Err(at!(BitmapError::UnsupportedVariant(
                        crate::UnsupportedKind::Feature,
                        "unsupported embedded JPEG frame type".into()
                    )));
                }
                MarkerKind::Sos | MarkerKind::Eoi => break,
                _ => {}
            }
        }
        Err(bad_header("missing JPEG frame header"))
    }

    pub(super) fn decode(
        payload: &[u8],
        expected: (u32, u32),
        limits: Option<&Limits>,
        stop: &dyn Stop,
    ) -> Result<PixelBuf> {
        stop_check(stop)?;
        let Header {
            dimensions,
            gray,
            has_icc,
        } = probe(payload, stop)?;
        dimensions_match(expected, dimensions, limits)?;
        let (output, layout, signature) = if gray {
            (JpegFormat::Gray, SampleLayout::GRAY8, b"GRAY")
        } else {
            (JpegFormat::Rgb, SampleLayout::RGB8, b"RGB ")
        };
        let config = zenjpeg::decoder::Limits::default()
            .max_pixels(max_pixels(limits))
            .max_memory(max_memory(limits));
        let decoder = Decoder::new()
            .limits(config)
            .strictness(Strictness::Strict)
            .auto_orient(false)
            .num_threads(1)
            .output_format(output)
            .preserve(PreserveConfig::none().icc(IccPreserve::All));
        let map_error = |error: zenjpeg::decoder::Error| match error.kind() {
            ErrorKind::Cancelled(reason) => at!(BitmapError::from(*reason)),
            ErrorKind::ResourceLimitExceeded { .. } | ErrorKind::ImageTooLarge { .. } => {
                at!(BitmapError::LimitExceeded(alloc::format!("{error}")))
            }
            _ => bad_data(error),
        };
        // XYB is converted to sRGB during decode. Resolve that before pixels
        // and preserved segments occupy the decode budget.
        let is_xyb = if has_icc && !gray {
            stop_check(stop)?;
            decoder.read_info(payload).map_err(map_error)?.is_xyb()
        } else {
            false
        };
        let mut decoded = decoder.decode(payload, stop).map_err(map_error)?;
        if decoded.dimensions() != expected || decoded.format() != output {
            return Err(bad_data("embedded JPEG returned an unexpected raster"));
        }
        let extras = decoded.take_extras();
        let pixels = decoded
            .into_pixels_u8()
            .ok_or_else(|| bad_data("missing JPEG samples"))?;
        let mut format = PixelFormat::from_layout_assuming_color(layout).map_err(bad_data)?;
        if let Some(extras) = extras
            && extras
                .segments_by_marker(0xe2)
                .any(|segment| segment.data.starts_with(b"ICC_PROFILE\0"))
        {
            let profile = extras
                .icc_profile()
                .and_then(|bytes| validated_profile(bytes, signature))
                .ok_or_else(|| bad_data("invalid embedded JPEG ICC profile"))?;
            check_output_size(pixels.len().saturating_add(profile.len()), limits)?;
            stop_check(stop)?;
            if !is_xyb {
                let color = ColorSpace::icc(
                    Arc::from(profile),
                    if gray { 1 } else { 3 },
                    AlphaMode::None,
                    icc_intent(profile),
                );
                format = PixelFormat::new(layout, color).map_err(bad_data)?;
            }
        }
        PixelBuf::from_bytes(pixels, expected.0, expected.1, format).map_err(buffer_error)
    }
}
