/// Image format detected from magic bytes.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ImageFormat {
    /// PNM family: PGM (P5), PPM (P6), PAM (P7), PFM (Pf/PF).
    Pnm,
    /// BMP (Windows bitmap).
    Bmp,
    /// Farbfeld (RGBA 16-bit).
    Farbfeld,
    /// QOI (Quite OK Image).
    Qoi,
    /// TGA (Targa).
    Tga,
    /// Radiance HDR (RGBE).
    Hdr,
}

/// Internal storage tags shared across independently enabled codecs.
#[allow(dead_code)] // Single-codec builds use only the layouts that codec can carry.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum PixelLayout {
    /// Single channel, 8-bit grayscale.
    Gray8,
    /// Single channel, 16-bit grayscale (native endian).
    Gray16,
    /// 3 channels, 8-bit RGB.
    Rgb8,
    /// 3 channels, 16-bit RGB (native endian).
    Rgb16,
    /// 4 channels, 8-bit RGBA.
    Rgba8,
    /// 3 channels, 8-bit BGR.
    Bgr8,
    /// 4 channels, 8-bit BGRA.
    Bgra8,
    /// 4 channels, 8-bit BGRX (opaque; 4th byte is padding, not alpha).
    Bgrx8,
    /// Single channel, 32-bit float grayscale.
    GrayF32,
    /// 3 channels, 32-bit float RGB.
    RgbF32,
    /// 4 channels, 16-bit RGBA (native endian).
    Rgba16,
    // Append new variants to preserve the published numeric discriminants.
    /// Two 8-bit channels, grayscale and straight alpha.
    GrayAlpha8,
    /// Two native-endian 16-bit channels, grayscale and straight alpha.
    GrayAlpha16,
    /// Radiance photometric CIE XYZ, three native-endian f32 samples.
    XyzF32,
}

#[allow(dead_code)] // Single-codec builds also use a subset of these shared mappings.
impl PixelLayout {
    pub(crate) const XYZF32_RADIANCE: zenpixels::PixelFormat = zenpixels::PixelFormat::new_const(
        zenpixels::SampleLayout::XYZF32,
        zenpixels::ColorSpace::xyz(
            zenpixels::WhitePoint::E,
            zenpixels::AlphaMode::None,
            zenpixels::DiffuseWhite::new(1.0),
        ),
    );

    pub(crate) const GRAYA16_SRGB: zenpixels::PixelFormat = zenpixels::PixelFormat::new_const(
        zenpixels::SampleLayout::GRAYA16,
        zenpixels::ColorSpace::gray(
            zenpixels::Transfer::Srgb,
            zenpixels::SignalRange::Full,
            zenpixels::AlphaMode::Straight,
            None,
        ),
    );

    pub(crate) fn default_format(self) -> zenpixels::PixelFormat {
        use zenpixels::PixelFormat as Format;
        match self {
            Self::Gray8 => Format::GRAY8_SRGB,
            Self::GrayAlpha8 => Format::GRAYA8_SRGB,
            Self::Gray16 => Format::GRAY16_SRGB,
            Self::GrayAlpha16 => Self::GRAYA16_SRGB,
            Self::Rgb8 => Format::RGB8_SRGB,
            Self::Rgb16 => Format::RGB16_SRGB,
            Self::Rgba8 => Format::RGBA8_SRGB,
            Self::Bgr8 => Format::BGR8_SRGB,
            Self::Bgra8 => Format::BGRA8_SRGB,
            Self::Bgrx8 => Format::BGRX8_SRGB,
            Self::GrayF32 => Format::GRAYF32_LINEAR,
            Self::RgbF32 => Format::RGBF32_LINEAR,
            Self::Rgba16 => Format::RGBA16_SRGB,
            Self::XyzF32 => Self::XYZF32_RADIANCE,
        }
    }

    /// Bytes per pixel for this layout.
    pub fn bytes_per_pixel(&self) -> usize {
        self.default_format().layout().bytes_per_pixel()
    }

    /// Number of channels.
    pub fn channels(&self) -> usize {
        self.default_format().layout().channels()
    }
}

#[cfg(test)]
mod tests {
    use super::PixelLayout::*;

    #[test]
    fn historical_pixel_layout_discriminants_are_stable() {
        for (discriminant, layout) in [
            Gray8, Gray16, Rgb8, Rgb16, Rgba8, Bgr8, Bgra8, Bgrx8, GrayF32, RgbF32, Rgba16,
        ]
        .into_iter()
        .enumerate()
        {
            assert_eq!(layout as usize, discriminant, "{layout:?}");
        }
    }
}
