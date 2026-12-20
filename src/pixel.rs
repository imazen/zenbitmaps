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
    /// Windows icon container (ICO).
    Ico,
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

/// Validate a tightly packed byte slice for a specific named [`zenpixels::PixelFormat`]
/// and construct a display-order [`zenpixels::PixelView`].
///
/// Rejects zero dimensions, dimension/stride overflow, short slices, trailing
/// bytes beyond `width * height * bytes_per_pixel`, and misaligned pointers for
/// multi-byte sample types (`U16`, `F32`).
#[cfg(any(
    feature = "pnm",
    feature = "farbfeld",
    feature = "bmp",
    feature = "qoi",
    feature = "tga",
    feature = "hdr",
    feature = "ico",
))]
pub(crate) fn packed_byte_view<'a>(
    bytes: &'a [u8],
    width: u32,
    height: u32,
    format: zenpixels::PixelFormat,
) -> crate::Result<zenpixels::PixelView<'a>> {
    use crate::error::BitmapError;
    use whereat::at;

    if width == 0 || height == 0 {
        return Err(at!(BitmapError::Unrepresentable(
            "packed pixel dimensions must be non-zero"
        )));
    }
    let bpp = format.layout().bytes_per_pixel();
    let row_bytes = (width as usize)
        .checked_mul(bpp)
        .ok_or_else(|| at!(BitmapError::DimensionsTooLarge { width, height }))?;
    let expected = row_bytes
        .checked_mul(height as usize)
        .ok_or_else(|| at!(BitmapError::DimensionsTooLarge { width, height }))?;
    if bytes.len() < expected {
        return Err(at!(BitmapError::BufferTooSmall {
            needed: expected,
            actual: bytes.len(),
        }));
    }
    if bytes.len() > expected {
        return Err(at!(BitmapError::Unrepresentable(
            "packed pixel byte slice length exceeds width * height * bytes_per_pixel"
        )));
    }
    let align = format.sample().byte_size();
    if align > 1 && bytes.as_ptr().align_offset(align) != 0 {
        return Err(at!(BitmapError::Unrepresentable(
            "packed pixel byte slice is not aligned to its sample type"
        )));
    }
    zenpixels::PixelView::new(bytes, width, height, row_bytes, format).map_err(|_| {
        at!(BitmapError::Unrepresentable(
            "invalid packed pixel byte view"
        ))
    })
}

/// Check that a view in display order with [`zenpixels::AlphaMode::Opaque`]
/// actually stores opaque alpha in every pixel before a raw writer emits it.
#[cfg(any(
    feature = "pnm",
    feature = "farbfeld",
    feature = "bmp",
    feature = "qoi",
    feature = "tga",
    feature = "ico",
    all(feature = "zencodec", feature = "hdr"),
))]
#[inline]
pub(crate) fn validate_opaque_alpha(
    pixels: &zenpixels::PixelView<'_>,
    stop: &dyn enough::Stop,
) -> crate::Result<()> {
    crate::require_display_order(pixels)?;
    let format = pixels.format();
    if format.alpha() != zenpixels::AlphaMode::Opaque || pixels.attached_claims().all_opaque {
        return Ok(());
    }
    validate_opaque_alpha_rows(pixels, stop)
}

#[cfg(any(
    feature = "pnm",
    feature = "farbfeld",
    feature = "bmp",
    feature = "qoi",
    feature = "tga",
    feature = "ico",
    all(feature = "zencodec", feature = "hdr"),
))]
#[cold]
#[inline(never)]
fn validate_opaque_alpha_rows(
    pixels: &zenpixels::PixelView<'_>,
    stop: &dyn enough::Stop,
) -> crate::Result<()> {
    use crate::error::BitmapError;
    use whereat::at;
    use zenpixels::{BitPacking, ChannelOrder, SampleType};

    let format = pixels.format();
    let layout = format.layout();
    let bpp = layout.bytes_per_pixel();
    let width = pixels.width() as usize;
    let height = pixels.height();
    let err_non_opaque = || {
        at!(BitmapError::Unrepresentable(
            "opaque-tagged pixel view contains non-opaque stored alpha"
        ))
    };

    match layout.packing() {
        BitPacking::Full => {
            let alpha_idx = match layout.order() {
                ChannelOrder::GrayAlpha => 1usize,
                ChannelOrder::Rgba | ChannelOrder::Bgra => 3usize,
                _ => {
                    return Err(at!(BitmapError::Unrepresentable(
                        "opaque-tagged pixel view has no alpha channel"
                    )));
                }
            };
            let sample_size = layout.sample().byte_size();
            let alpha_off = alpha_idx * sample_size;
            match layout.sample() {
                SampleType::U8 => {
                    for y in 0..height {
                        let active = &pixels.row(y)[..width * bpp];
                        for block in active.chunks(4096 * bpp) {
                            stop.check().map_err(|r| at!(BitmapError::from(r)))?;
                            if block
                                .chunks_exact(bpp)
                                .any(|pixel| pixel[alpha_off] != u8::MAX)
                            {
                                return Err(err_non_opaque());
                            }
                        }
                    }
                }
                SampleType::U16 => {
                    for y in 0..height {
                        let active = &pixels.row(y)[..width * bpp];
                        for block in active.chunks(4096 * bpp) {
                            stop.check().map_err(|r| at!(BitmapError::from(r)))?;
                            if block.chunks_exact(bpp).any(|pixel| {
                                u16::from_ne_bytes([pixel[alpha_off], pixel[alpha_off + 1]])
                                    != u16::MAX
                            }) {
                                return Err(err_non_opaque());
                            }
                        }
                    }
                }
                SampleType::F32 => {
                    for y in 0..height {
                        let active = &pixels.row(y)[..width * bpp];
                        for block in active.chunks(4096 * bpp) {
                            stop.check().map_err(|r| at!(BitmapError::from(r)))?;
                            if block.chunks_exact(bpp).any(|pixel| {
                                let word = [
                                    pixel[alpha_off],
                                    pixel[alpha_off + 1],
                                    pixel[alpha_off + 2],
                                    pixel[alpha_off + 3],
                                ];
                                f32::from_ne_bytes(word) != 1.0
                            }) {
                                return Err(err_non_opaque());
                            }
                        }
                    }
                }
                _ => {
                    return Err(at!(BitmapError::Unrepresentable(
                        "unsupported sample type for opaque-tagged pixel view"
                    )));
                }
            }
        }
        BitPacking::Bitfields { bits, shifts } => {
            if !matches!(layout.order(), ChannelOrder::Rgba | ChannelOrder::Bgra) {
                return Err(at!(BitmapError::Unrepresentable(
                    "opaque-tagged bitfield view must carry an alpha channel"
                )));
            }
            let alpha_bits = bits[3];
            let alpha_shift = shifts[3];
            if alpha_bits == 0 || (alpha_bits as usize) + (alpha_shift as usize) > bpp * 8 {
                return Err(at!(BitmapError::Unrepresentable(
                    "invalid alpha bitfield for opaque-tagged pixel view"
                )));
            }
            let mask: u64 = if alpha_bits == 64 {
                u64::MAX
            } else {
                ((1u64 << alpha_bits) - 1) << alpha_shift
            };
            match (layout.sample(), bpp) {
                (SampleType::U16, 2) => {
                    let mask16 = mask as u16;
                    for y in 0..height {
                        let active = &pixels.row(y)[..width * 2];
                        for block in active.chunks(4096 * 2) {
                            stop.check().map_err(|r| at!(BitmapError::from(r)))?;
                            if block
                                .as_chunks::<2>()
                                .0
                                .iter()
                                .any(|&word| (u16::from_ne_bytes(word) & mask16) != mask16)
                            {
                                return Err(err_non_opaque());
                            }
                        }
                    }
                }
                (SampleType::U32, 4) => {
                    let mask32 = mask as u32;
                    for y in 0..height {
                        let active = &pixels.row(y)[..width * 4];
                        for block in active.chunks(4096 * 4) {
                            stop.check().map_err(|r| at!(BitmapError::from(r)))?;
                            if block
                                .as_chunks::<4>()
                                .0
                                .iter()
                                .any(|&word| (u32::from_ne_bytes(word) & mask32) != mask32)
                            {
                                return Err(err_non_opaque());
                            }
                        }
                    }
                }
                _ => {
                    return Err(at!(BitmapError::Unrepresentable(
                        "unsupported bitfield storage for opaque-tagged pixel view"
                    )));
                }
            }
        }
        _ => {
            return Err(at!(BitmapError::Unrepresentable(
                "unsupported bit packing for opaque-tagged pixel view"
            )));
        }
    }
    Ok(())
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

    #[cfg(any(
        feature = "pnm",
        feature = "farbfeld",
        feature = "bmp",
        feature = "qoi",
        feature = "tga",
        feature = "ico"
    ))]
    #[test]
    fn validate_opaque_alpha_covers_u8_u16_f32_and_bitfields() {
        use super::validate_opaque_alpha;
        use enough::Unstoppable;
        use zenpixels::{
            AlphaMode, BitPacking, ChannelOrder, ColorSpace, PixelFormat, PixelView, Primaries,
            SampleLayout, SampleType, SignalRange, Transfer,
        };

        let opaque_rgb = ColorSpace::rgb(
            Primaries::Bt709,
            Transfer::Srgb,
            SignalRange::Full,
            AlphaMode::Opaque,
            None,
        );
        let opaque_lin = ColorSpace::rgb(
            Primaries::Bt709,
            Transfer::Linear,
            SignalRange::Full,
            AlphaMode::Opaque,
            None,
        );

        // U8 RGBA8
        let f_u8 = PixelFormat::new(SampleLayout::RGBA8, opaque_rgb.clone()).unwrap();
        assert!(
            validate_opaque_alpha(
                &PixelView::from_bytes(&[10, 20, 30, 255], 1, 1, f_u8.clone()).unwrap(),
                &Unstoppable
            )
            .is_ok()
        );
        assert!(
            validate_opaque_alpha(
                &PixelView::from_bytes(&[10, 20, 30, 254], 1, 1, f_u8).unwrap(),
                &Unstoppable
            )
            .is_err()
        );

        // U16 RGBA16
        let f_u16 = PixelFormat::new(SampleLayout::RGBA16, opaque_rgb.clone()).unwrap();
        let ok16: [u16; 4] = [1, 2, 3, u16::MAX];
        let bad16: [u16; 4] = [1, 2, 3, u16::MAX - 1];
        assert!(
            validate_opaque_alpha(
                &PixelView::from_samples(&ok16, 1, 1, f_u16.clone()).unwrap(),
                &Unstoppable
            )
            .is_ok()
        );
        assert!(
            validate_opaque_alpha(
                &PixelView::from_samples(&bad16, 1, 1, f_u16).unwrap(),
                &Unstoppable
            )
            .is_err()
        );

        // F32 RGBAF32
        let f_f32 = PixelFormat::new(SampleLayout::RGBAF32, opaque_lin).unwrap();
        let ok32: [f32; 4] = [0.2, 0.4, 0.6, 1.0];
        let bad32: [f32; 4] = [0.2, 0.4, 0.6, 0.5];
        assert!(
            validate_opaque_alpha(
                &PixelView::from_samples(&ok32, 1, 1, f_f32.clone()).unwrap(),
                &Unstoppable
            )
            .is_ok()
        );
        assert!(
            validate_opaque_alpha(
                &PixelView::from_samples(&bad32, 1, 1, f_f32).unwrap(),
                &Unstoppable
            )
            .is_err()
        );

        // U16 bitfields (ARGB1555)
        let bf16 = SampleLayout::new(SampleType::U16, ChannelOrder::Rgba)
            .try_with_packing(BitPacking::Bitfields {
                bits: [5, 5, 5, 1],
                shifts: [10, 5, 0, 15],
            })
            .unwrap();
        let f_bf16 = PixelFormat::new(bf16, opaque_rgb.clone()).unwrap();
        assert!(
            validate_opaque_alpha(
                &PixelView::from_bytes(&0xFC00u16.to_ne_bytes(), 1, 1, f_bf16.clone()).unwrap(),
                &Unstoppable
            )
            .is_ok()
        );
        assert!(
            validate_opaque_alpha(
                &PixelView::from_bytes(&0x7C00u16.to_ne_bytes(), 1, 1, f_bf16).unwrap(),
                &Unstoppable
            )
            .is_err()
        );

        // U32 bitfields (A2R10G10B10)
        let bf32 = SampleLayout::new(SampleType::U32, ChannelOrder::Rgba)
            .try_with_packing(BitPacking::Bitfields {
                bits: [10, 10, 10, 2],
                shifts: [20, 10, 0, 30],
            })
            .unwrap();
        let f_bf32 = PixelFormat::new(bf32, opaque_rgb).unwrap();
        assert!(
            validate_opaque_alpha(
                &PixelView::from_bytes(&0xC000_03FFu32.to_ne_bytes(), 1, 1, f_bf32.clone())
                    .unwrap(),
                &Unstoppable
            )
            .is_ok()
        );
        assert!(
            validate_opaque_alpha(
                &PixelView::from_bytes(&0x4000_03FFu32.to_ne_bytes(), 1, 1, f_bf32).unwrap(),
                &Unstoppable
            )
            .is_err()
        );
    }
}
