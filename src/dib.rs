//! Embedded JPEG and PNG payloads in Windows device-independent bitmaps.
//!
//! GDI accepts the bitmap information header and compressed payload separately.
//! For a file that includes the BMP file header, use [`crate::decode_bmp_raster`].

use alloc::{sync::Arc, vec::Vec};
use whereat::at;
use zenpixels::{ColorSpace, PixelBuf, PixelFormat};

use crate::embedded::{
    append, bad_data, bad_header, dimensions_match, le16, le32, max_memory, stop_check,
};
use crate::limits::check_output_size;
use crate::{BitmapError, BmpCalibration, BmpColorReference, Limits, Result, Stop};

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
    color: Option<OuterColor>,
}

struct OuterProfile {
    range: core::ops::Range<usize>,
    intent: u32,
}

enum OuterColor {
    Embedded(OuterProfile),
    Linked(OuterProfile),
    Calibrated(BmpCalibration),
}

impl OuterColor {
    fn reference<'a>(&self, header: &'a [u8]) -> Result<Option<BmpColorReference<'a>>> {
        match self {
            Self::Embedded(_) => Ok(None),
            Self::Calibrated(calibration) => Ok(Some(BmpColorReference::Calibrated(*calibration))),
            Self::Linked(profile) => {
                let field = header
                    .get(profile.range.clone())
                    .ok_or_else(|| at!(BitmapError::UnexpectedEof))?;
                let end = field
                    .iter()
                    .position(|&byte| byte == 0)
                    .filter(|&n| n > 0)
                    .ok_or_else(|| bad_header("invalid compressed DIB linked ICC name"))?;
                Ok(Some(BmpColorReference::Linked {
                    name: &field[..end],
                    intent: profile.intent,
                }))
            }
        }
    }

    fn profile_range(&self) -> Option<&core::ops::Range<usize>> {
        match self {
            Self::Embedded(profile) | Self::Linked(profile) => Some(&profile.range),
            Self::Calibrated(_) => None,
        }
    }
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
        use crate::bmp::color::{CS_EMBEDDED, CS_LINKED, MAX_ICC_BYTES};
        let color = if size < 108 {
            None
        } else {
            match le32(data, 56) {
                0x7352_4742 | 0x5769_6e20 => None,
                0 => {
                    let endpoints = core::array::from_fn(|channel| {
                        core::array::from_fn(|axis| {
                            le32(data, 60 + (channel * 3 + axis) * 4) as i32
                        })
                    });
                    let gamma = core::array::from_fn(|channel| le32(data, 96 + channel * 4));
                    let mut calibration = BmpCalibration::new(endpoints, gamma);
                    if size == 124 {
                        calibration = calibration.with_intent(le32(data, 108));
                    }
                    Some(OuterColor::Calibrated(calibration))
                }
                code @ (CS_EMBEDDED | CS_LINKED)
                    if size == 124 && le32(data, 112) != 0 && le32(data, 116) != 0 =>
                {
                    let start = le32(data, 112) as usize;
                    let len = le32(data, 116) as usize;
                    let end = start
                        .checked_add(len)
                        .ok_or_else(|| bad_header("invalid DIB ICC range"))?;
                    let minimum = if code == CS_EMBEDDED { 132 } else { 2 };
                    if start < size || !(minimum..=MAX_ICC_BYTES).contains(&len) {
                        return Err(bad_header("invalid DIB ICC range"));
                    }
                    let profile = OuterProfile {
                        range: start..end,
                        intent: le32(data, 108),
                    };
                    Some(if code == CS_EMBEDDED {
                        OuterColor::Embedded(profile)
                    } else {
                        OuterColor::Linked(profile)
                    })
                }
                _ => return Err(unsupported_outer()),
            }
        };
        let payload_len = le32(data, 20) as usize;
        if payload_len == 0 {
            return Err(bad_header("missing compressed DIB payload size"));
        }
        Ok(Self {
            compression: Compression::from_code(le32(data, 16))?,
            dimensions: (width as u32, height.unsigned_abs()),
            payload_len,
            color,
        })
    }

    fn decode(
        &self,
        header_data: &[u8],
        payload: &[u8],
        limits: Option<&Limits>,
        stop: &dyn Stop,
        resolve: impl FnOnce(BmpColorReference<'_>) -> Result<Option<Arc<[u8]>>>,
    ) -> Result<PixelBuf> {
        let payload = payload
            .get(..self.payload_len)
            .ok_or_else(|| at!(BitmapError::UnexpectedEof))?;
        let Some(outer) = &self.color else {
            return self
                .compression
                .decode(payload, self.dimensions, limits, stop);
        };
        crate::limits::check_dimensions(self.dimensions.0, self.dimensions.1, limits)?;
        let resolved;
        let (profile, intent) = if let OuterColor::Embedded(embedded) = outer {
            resolved = None;
            let bytes = header_data
                .get(embedded.range.clone())
                .ok_or_else(|| at!(BitmapError::UnexpectedEof))?;
            (bytes, Some(embedded.intent))
        } else {
            let reference = outer
                .reference(header_data)?
                .expect("calibrated or linked DIB");
            stop_check(stop)?;
            resolved = resolve(reference)?;
            let profile = resolved.as_deref().ok_or_else(unsupported_outer)?;
            let intent = match reference {
                BmpColorReference::Calibrated(calibration) => calibration.intent(),
                BmpColorReference::Linked { intent, .. } => Some(intent),
            };
            (profile, intent)
        };
        let intent = intent.and_then(crate::bmp::color::windows_intent);
        if profile.len() > crate::bmp::color::MAX_ICC_BYTES {
            return Err(bad_header("resolved DIB ICC is too large"));
        }
        check_output_size(profile.len(), limits)?;
        let decoder_limits = Limits {
            max_memory_bytes: Some(max_memory(limits) - profile.len() as u64),
            ..limits.cloned().unwrap_or_default()
        };
        let pixels =
            self.compression
                .decode(payload, self.dimensions, Some(&decoder_limits), stop)?;
        stop_check(stop)?;
        let format = pixels.format();
        let gray = format.order().is_gray_family();
        let signature = if gray { b"GRAY" } else { b"RGB " };
        let profile = crate::bmp::color::validated_profile(profile, signature)
            .filter(|icc| resolved.is_none() || icc.len() == profile.len())
            .ok_or_else(|| bad_data("DIB ICC does not match the decoded raster"))?;
        let (profile_arc, profile_intent) = if let ColorSpace::Icc {
            profile: inner,
            intent,
            ..
        } = format.color()
        {
            if inner.as_ref() != profile {
                return Err(bad_data("compressed DIB contains conflicting ICC profiles"));
            }
            (inner.clone(), *intent)
        } else {
            if payload_declares_color(self.compression, payload, stop)? {
                return Err(bad_data(
                    "DIB ICC conflicts with the payload color description",
                ));
            }
            (
                resolved
                    .as_ref()
                    .cloned()
                    .unwrap_or_else(|| Arc::from(profile)),
                crate::bmp::color::icc_intent(profile),
            )
        };
        let color = ColorSpace::icc(
            profile_arc,
            if gray { 1 } else { 3 },
            format.alpha(),
            intent.unwrap_or(profile_intent),
        );
        let descriptor = PixelFormat::new(format.layout(), color).map_err(bad_data)?;
        pixels
            .relabel_format(descriptor)
            .map_err(crate::decode::buffer_error)
    }
}

fn payload_declares_color(
    compression: Compression,
    payload: &[u8],
    stop: &dyn Stop,
) -> Result<bool> {
    match compression {
        #[cfg(feature = "dib-jpeg")]
        Compression::Jpeg => {
            use zenjpeg::container::MarkerKind;
            for marker in zenjpeg::container::iter(payload) {
                stop_check(stop)?;
                match marker.kind {
                    MarkerKind::App(2) if marker.payload.starts_with(b"ICC_PROFILE\0") => {
                        return Ok(true);
                    }
                    MarkerKind::Sos | MarkerKind::Eoi => break,
                    _ => {}
                }
            }
            Ok(false)
        }
        #[cfg(feature = "dib-png")]
        Compression::Png => {
            let mut remaining = &payload[8..];
            while let Some((header, rest)) = remaining.split_first_chunk::<8>() {
                stop_check(stop)?;
                match &header[4..] {
                    b"iCCP" | b"sRGB" | b"gAMA" | b"cHRM" | b"cICP" => return Ok(true),
                    b"IDAT" | b"IEND" => return Ok(false),
                    _ => {}
                }
                let len = u32::from_be_bytes(*header.first_chunk().expect("chunk size")) as usize;
                remaining = len
                    .checked_add(4)
                    .and_then(|n| rest.get(n..))
                    .ok_or_else(|| at!(BitmapError::UnexpectedEof))?;
            }
            Ok(false)
        }
        #[cfg(not(all(feature = "dib-png", feature = "dib-jpeg")))]
        other => Err(other.disabled()),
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
    Header::parse(header)?.decode(header, payload, limits, &stop, |_| Ok(None))
}

/// Read a linked profile name or calibrated RGB values from a compressed DIB.
pub fn inspect_dib_color_reference(header: &[u8]) -> Result<Option<BmpColorReference<'_>>> {
    match Header::parse(header)?.color {
        Some(color) => color.reference(header),
        None => Ok(None),
    }
}

/// Decode a compressed DIB using an explicit ICC resolver for linked or calibrated color.
pub fn decode_dib_resolving_color(
    header: &[u8],
    payload: &[u8],
    limits: Option<&Limits>,
    stop: impl Stop,
    resolve: impl FnOnce(BmpColorReference<'_>) -> Result<Option<Arc<[u8]>>>,
) -> Result<PixelBuf> {
    stop_check(&stop)?;
    Header::parse(header)?.decode(header, payload, limits, &stop, resolve)
}

fn unsupported_outer() -> crate::At<BitmapError> {
    at!(BitmapError::UnsupportedVariant(
        crate::UnsupportedKind::Feature,
        "compressed DIB outer color requires a valid embedded or caller-supplied ICC profile"
            .into(),
    ))
}

pub(crate) fn decode_embedded_bmp(
    data: &[u8],
    limits: Option<&Limits>,
    stop: &dyn Stop,
) -> Result<Option<PixelBuf>> {
    decode_embedded_bmp_resolving(data, limits, stop, |_| Ok(None))
}

pub(crate) fn decode_embedded_bmp_resolving(
    data: &[u8],
    limits: Option<&Limits>,
    stop: &dyn Stop,
    resolve: impl FnOnce(BmpColorReference<'_>) -> Result<Option<Arc<[u8]>>>,
) -> Result<Option<PixelBuf>> {
    let Some((header, offset)) = embedded_bmp_header(data)? else {
        return Ok(None);
    };
    header
        .decode(&data[14..], &data[offset..], limits, stop, resolve)
        .map(Some)
}

pub(crate) fn inspect_embedded_bmp_reference<'a>(
    data: &'a [u8],
    stop: &dyn Stop,
) -> Result<Option<Option<BmpColorReference<'a>>>> {
    stop_check(stop)?;
    let Some((header, _)) = embedded_bmp_header(data)? else {
        return Ok(None);
    };
    crate::limits::check_dimensions(header.dimensions.0, header.dimensions.1, None)?;
    match &header.color {
        Some(color) => color.reference(&data[14..]).map(Some),
        None => Ok(Some(None)),
    }
}

fn embedded_bmp_header(data: &[u8]) -> Result<Option<(Header, usize)>> {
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
        let pixel_start = offset - 14;
        let pixel_end = pixel_start
            .checked_add(header.payload_len)
            .ok_or_else(|| bad_header("compressed BMP payload size overflow"))?;
        if let Some(range) = header.color.as_ref().and_then(OuterColor::profile_range)
            && range.start < pixel_end
            && range.end > pixel_start
        {
            return Err(bad_header("DIB ICC overlaps the compressed payload"));
        }
        if pixel_end > data.len() - 14 {
            return Err(at!(BitmapError::UnexpectedEof));
        }
        return Ok(Some((header, offset)));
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
    // The payload carries its own row order. Windows reserves negative
    // heights for BI_RGB and BI_BITFIELDS.
    header[8..12].copy_from_slice(&height.to_le_bytes());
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
    wrap(&header, payload, &[], limits)
}

/// Wrap an untagged JPEG or PNG in a V5 BMP with a matching embedded ICC profile.
/// The compressed payload and profile are copied byte for byte.
pub fn wrap_bmp_with_profile(
    compression: Compression,
    payload: &[u8],
    profile: &[u8],
    intent: zenpixels::RenderingIntent,
    limits: Option<&Limits>,
    stop: impl Stop,
) -> Result<Vec<u8>> {
    let base = compressed_dib_header(compression, payload, limits, &stop)?;
    if payload_declares_color(compression, payload, &stop)? {
        return Err(bad_data(
            "the compressed payload already declares its color space",
        ));
    }
    let gray = match compression {
        #[cfg(feature = "dib-jpeg")]
        Compression::Jpeg => jpeg::probe(payload, &stop)?.gray,
        #[cfg(feature = "dib-png")]
        Compression::Png => matches!(
            *payload
                .get(25)
                .ok_or_else(|| at!(BitmapError::UnexpectedEof))?,
            0 | 4
        ),
        #[cfg(not(all(feature = "dib-png", feature = "dib-jpeg")))]
        other => return Err(other.disabled()),
    };
    let signature = if gray { b"GRAY" } else { b"RGB " };
    if profile.len() > crate::bmp::color::MAX_ICC_BYTES
        || crate::bmp::color::validated_profile(profile, signature).map(<[u8]>::len)
            != Some(profile.len())
    {
        return Err(bad_data("DIB ICC does not match the compressed payload"));
    }
    let mut header = [0; 124];
    header[..40].copy_from_slice(&base);
    header[..4].copy_from_slice(&124u32.to_le_bytes());
    header[56..60].copy_from_slice(&crate::bmp::color::CS_EMBEDDED.to_le_bytes());
    let intent = match intent {
        zenpixels::RenderingIntent::Saturation => 1u32,
        zenpixels::RenderingIntent::RelativeColorimetric => 2,
        zenpixels::RenderingIntent::Perceptual => 4,
        zenpixels::RenderingIntent::AbsoluteColorimetric => 8,
        _ => return Err(bad_data("unsupported BMP rendering intent")),
    };
    header[108..112].copy_from_slice(&intent.to_le_bytes());
    let profile_offset = u32::try_from(payload.len())
        .ok()
        .and_then(|size| size.checked_add(124))
        .ok_or_else(|| bad_header("DIB profile offset exceeds 4 GiB"))?;
    header[112..116].copy_from_slice(&profile_offset.to_le_bytes());
    header[116..120].copy_from_slice(&(profile.len() as u32).to_le_bytes());
    wrap(&header, payload, profile, limits)
}

/// Wrap an untagged JPEG or PNG with a calibrated or linked BMP color description.
pub fn wrap_bmp_with_color_reference(
    compression: Compression,
    payload: &[u8],
    reference: BmpColorReference<'_>,
    limits: Option<&Limits>,
    stop: impl Stop,
) -> Result<Vec<u8>> {
    let base = compressed_dib_header(compression, payload, limits, &stop)?;
    if payload_declares_color(compression, payload, &stop)? {
        return Err(bad_data(
            "the compressed payload already declares its color space",
        ));
    }
    let mut header = [0; 124];
    header[..40].copy_from_slice(&base);
    match reference {
        BmpColorReference::Calibrated(calibration) => {
            let size = if calibration.intent().is_some() {
                124u32
            } else {
                108
            };
            header[..4].copy_from_slice(&size.to_le_bytes());
            for (field, value) in header[60..96]
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .zip(calibration.endpoints().into_iter().flatten())
            {
                *field = value.to_le_bytes();
            }
            for (field, value) in header[96..108]
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .zip(calibration.gamma())
            {
                *field = value.to_le_bytes();
            }
            if let Some(intent) = calibration.intent() {
                header[108..112].copy_from_slice(&intent.to_le_bytes());
            }
            wrap(&header[..size as usize], payload, &[], limits)
        }
        BmpColorReference::Linked { name, intent } => {
            if name.is_empty()
                || name.contains(&0)
                || name.len() >= crate::bmp::color::MAX_ICC_BYTES
            {
                return Err(bad_data("invalid compressed DIB linked ICC name"));
            }
            header[..4].copy_from_slice(&124u32.to_le_bytes());
            header[56..60].copy_from_slice(&crate::bmp::color::CS_LINKED.to_le_bytes());
            header[108..112].copy_from_slice(&intent.to_le_bytes());
            let offset = u32::try_from(payload.len())
                .ok()
                .and_then(|len| len.checked_add(124))
                .ok_or_else(|| bad_header("DIB profile offset exceeds 4 GiB"))?;
            header[112..116].copy_from_slice(&offset.to_le_bytes());
            header[116..120].copy_from_slice(&((name.len() + 1) as u32).to_le_bytes());
            let mut name_bytes = Vec::new();
            append(&mut name_bytes, name)?;
            append(&mut name_bytes, &[0])?;
            wrap(&header, payload, &name_bytes, limits)
        }
    }
}

fn wrap(header: &[u8], payload: &[u8], profile: &[u8], limits: Option<&Limits>) -> Result<Vec<u8>> {
    let mut file_header = [0; 14];
    let offset = (14 + header.len()) as u32;
    let size = u32::try_from(payload.len())
        .ok()
        .and_then(|len| len.checked_add(offset))
        .and_then(|len| len.checked_add(profile.len() as u32))
        .ok_or_else(|| bad_header("BMP file exceeds 4 GiB"))?;
    check_output_size(size as usize, limits)?;
    file_header[..2].copy_from_slice(b"BM");
    file_header[2..6].copy_from_slice(&size.to_le_bytes());
    file_header[10..].copy_from_slice(&offset.to_le_bytes());
    let mut output = Vec::new();
    append(&mut output, &file_header)?;
    append(&mut output, header)?;
    append(&mut output, payload)?;
    append(&mut output, profile)?;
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
        pub(super) gray: bool,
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
