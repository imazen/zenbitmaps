use alloc::sync::Arc;

use zenpixels::{AlphaMode, ColorSpace, PixelFormat, RenderingIntent};

use crate::PixelLayout;

pub(crate) const CS_EMBEDDED: u32 = 0x4D42_4544;
#[cfg(feature = "inventory")]
pub(crate) const CS_LINKED: u32 = 0x4C49_4E4B;
const CS_SRGB: u32 = 0x7352_4742;
const CS_WINDOWS: u32 = 0x5769_6E20;
// Use the same default budget as zencodec's metadata rewrite API.
pub(crate) const MAX_ICC_BYTES: usize = 16 << 20;

fn field(data: &[u8], offset: usize) -> Option<u32> {
    Some(u32::from_le_bytes(
        data.get(offset..offset + 4)?.try_into().ok()?,
    ))
}

pub(super) fn embedded_offset(data: &[u8]) -> Option<usize> {
    (field(data, 14 + 56)? == CS_EMBEDDED)
        .then(|| (field(data, 14 + 112)? as usize).checked_add(14))
        .flatten()
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum BmpColor {
    Srgb,
    Untagged,
    Embedded {
        start: usize,
        len: usize,
        intent: Option<RenderingIntent>,
    },
}

impl BmpColor {
    pub(crate) fn parse(data: &[u8], dib_size: u32, pixel_end: Option<usize>) -> Self {
        if dib_size < 108 {
            return Self::Srgb;
        }
        match field(data, 14 + 56) {
            Some(CS_SRGB | CS_WINDOWS) => Self::Srgb,
            Some(CS_EMBEDDED) if dib_size == 124 => {
                let start = embedded_offset(data);
                let len = field(data, 14 + 116).unwrap_or(0) as usize;
                match (start, pixel_end) {
                    (Some(start), Some(end))
                        if start >= end && (132..=MAX_ICC_BYTES).contains(&len) =>
                    {
                        let intent = match field(data, 14 + 108) {
                            Some(1) => Some(RenderingIntent::Saturation),
                            Some(2) => Some(RenderingIntent::RelativeColorimetric),
                            Some(4) => Some(RenderingIntent::Perceptual),
                            Some(8) => Some(RenderingIntent::AbsoluteColorimetric),
                            _ => None,
                        };
                        Self::Embedded { start, len, intent }
                    }
                    _ => Self::Untagged,
                }
            }
            _ => Self::Untagged,
        }
    }

    pub(crate) fn profile(self, data: &[u8], layout: PixelLayout) -> Option<&[u8]> {
        let Self::Embedded { start, len, .. } = self else {
            return None;
        };
        let bytes = data.get(start..start.checked_add(len)?)?;
        let format = layout.default_format();
        let signature = if format.layout().order().is_gray_family() {
            b"GRAY"
        } else {
            b"RGB "
        };
        validated_profile(bytes, signature)
    }

    pub(crate) fn format(self, data: &[u8], layout: PixelLayout, has_alpha: bool) -> PixelFormat {
        let format = layout.default_format();
        let sample_layout = format.layout();
        let alpha = if sample_layout.order().has_alpha_slot() && !has_alpha {
            AlphaMode::Opaque
        } else {
            format.alpha()
        };
        let color = match (self, self.profile(data, layout)) {
            (Self::Srgb, _) => format.color().clone().with_alpha(alpha),
            (Self::Embedded { intent, .. }, Some(bytes)) => {
                let channels = if sample_layout.order().is_gray_family() {
                    1
                } else {
                    3
                };
                let intent = intent.unwrap_or_else(|| icc_intent(bytes));
                ColorSpace::icc(Arc::from(bytes), channels, alpha, intent)
            }
            _ => ColorSpace::untagged(sample_layout.channels() as u8, alpha),
        };
        PixelFormat::new(sample_layout, color).expect("BMP color uses the decoded sample layout")
    }
}

pub(crate) fn icc_intent(bytes: &[u8]) -> RenderingIntent {
    match field(bytes, 64).map(u32::swap_bytes) {
        Some(1) => RenderingIntent::RelativeColorimetric,
        Some(2) => RenderingIntent::Saturation,
        Some(3) => RenderingIntent::AbsoluteColorimetric,
        _ => RenderingIntent::Perceptual,
    }
}

pub(crate) fn validated_profile<'a>(bytes: &'a [u8], signature: &[u8; 4]) -> Option<&'a [u8]> {
    if bytes.get(16..20)? != signature
        || !matches!(bytes.get(20..24), Some(b"XYZ " | b"Lab "))
        || zenpixels::validate_icc_structure(bytes).is_err()
    {
        return None;
    }
    // A decoded BMP range may include padding after the ICC profile.
    let declared_size = u32::from_be_bytes(bytes[..4].try_into().ok()?) as usize;
    bytes.get(..declared_size)
}

#[derive(Clone, Copy)]
pub(crate) struct EmbeddedProfile<'a> {
    pub(crate) bytes: &'a [u8],
    pub(crate) intent: u32,
}

#[cfg(any(feature = "zencodec", feature = "ico"))]
impl<'a> EmbeddedProfile<'a> {
    pub(crate) fn new(profile: &'a [u8], intent: RenderingIntent) -> Option<Self> {
        if !(132..=MAX_ICC_BYTES).contains(&profile.len())
            || validated_profile(profile, b"RGB ")?.len() != profile.len()
        {
            return None;
        }
        let intent = match intent {
            RenderingIntent::Saturation => 1,
            RenderingIntent::RelativeColorimetric => 2,
            RenderingIntent::Perceptual => 4,
            RenderingIntent::AbsoluteColorimetric => 8,
            _ => return None,
        };
        Some(Self {
            bytes: profile,
            intent,
        })
    }
}
