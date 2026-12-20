//! Construct checked views from the packed sample arrays used by the fixtures.
#![allow(dead_code)]

use whereat::ErrorAtExt;
#[cfg(any(
    feature = "pnm",
    feature = "farbfeld",
    feature = "bmp",
    feature = "qoi",
    feature = "tga",
    feature = "hdr"
))]
use zenbitmaps::Stop;
use zenbitmaps::{BitmapError, Result};
use zenpixels::{
    AlphaMode, ColorSpace, DiffuseWhite, PixelFormat, PixelView, SampleLayout, WhitePoint,
};

pub fn format(layout: SampleLayout) -> PixelFormat {
    match layout {
        SampleLayout::GRAY8 => PixelFormat::GRAY8_SRGB,
        SampleLayout::GRAY16 => PixelFormat::GRAY16_SRGB,
        SampleLayout::GRAYA8 => PixelFormat::GRAYA8_SRGB,
        SampleLayout::GRAYA16 => PixelFormat::new(
            layout,
            ColorSpace::gray(
                zenpixels::Transfer::Srgb,
                zenpixels::SignalRange::Full,
                AlphaMode::Straight,
                None,
            ),
        )
        .unwrap(),
        SampleLayout::RGB8 => PixelFormat::RGB8_SRGB,
        SampleLayout::RGB16 => PixelFormat::RGB16_SRGB,
        SampleLayout::RGBA8 => PixelFormat::RGBA8_SRGB,
        SampleLayout::RGBA16 => PixelFormat::RGBA16_SRGB,
        SampleLayout::BGR8 => PixelFormat::BGR8_SRGB,
        SampleLayout::BGRA8 => PixelFormat::BGRA8_SRGB,
        SampleLayout::BGRX8 => PixelFormat::BGRX8_SRGB,
        SampleLayout::GRAYF32 => PixelFormat::GRAYF32_LINEAR,
        SampleLayout::RGBF32 => PixelFormat::RGBF32_LINEAR,
        SampleLayout::XYZF32 => PixelFormat::new(
            layout,
            ColorSpace::xyz(WhitePoint::E, AlphaMode::None, DiffuseWhite::new(1.0)),
        )
        .unwrap(),
        _ => panic!("fixture layout {layout:?}"),
    }
}

pub fn view(pixels: &[u8], width: u32, height: u32, format: PixelFormat) -> Result<PixelView<'_>> {
    let needed = (width as usize)
        .checked_mul(height as usize)
        .and_then(|pixels| pixels.checked_mul(format.layout().bytes_per_pixel()))
        .ok_or_else(|| BitmapError::DimensionsTooLarge { width, height }.start_at())?;
    let samples = pixels.get(..needed).ok_or_else(|| {
        BitmapError::BufferTooSmall {
            needed,
            actual: pixels.len(),
        }
        .start_at()
    })?;
    PixelView::from_bytes(samples, width, height, format)
        .map_err(|error| BitmapError::InvalidData(error.to_string()).start_at())
}

#[cfg(feature = "pnm")]
pub fn encode_ppm(
    data: &[u8],
    w: u32,
    h: u32,
    layout: SampleLayout,
    stop: impl Stop,
) -> Result<Vec<u8>> {
    use zenbitmaps::{PnmAlphaPolicy, PnmIntegerOptions, PnmVariant};
    zenbitmaps::encode_pnm_variant_with_options(
        view(data, w, h, format(layout))?,
        PnmVariant::BinaryPpm,
        PnmIntegerOptions::new().with_alpha_policy(PnmAlphaPolicy::Discard),
        stop,
    )
}

#[cfg(feature = "pnm")]
pub fn encode_pgm(
    data: &[u8],
    w: u32,
    h: u32,
    layout: SampleLayout,
    stop: impl Stop,
) -> Result<Vec<u8>> {
    use zenbitmaps::{PnmAlphaPolicy, PnmGrayPolicy, PnmIntegerOptions, PnmVariant};
    zenbitmaps::encode_pnm_variant_with_options(
        view(data, w, h, format(layout))?,
        PnmVariant::BinaryPgm,
        PnmIntegerOptions::new()
            .with_alpha_policy(PnmAlphaPolicy::Discard)
            .with_gray_policy(PnmGrayPolicy::WeightedLuma),
        stop,
    )
}

#[cfg(feature = "pnm")]
pub fn encode_pam(
    data: &[u8],
    w: u32,
    h: u32,
    layout: SampleLayout,
    stop: impl Stop,
) -> Result<Vec<u8>> {
    zenbitmaps::encode_pnm_variant(
        view(data, w, h, format(layout))?,
        zenbitmaps::PnmVariant::Pam,
        stop,
    )
}

#[cfg(feature = "pnm")]
pub fn encode_pfm(
    data: &[u8],
    w: u32,
    h: u32,
    layout: SampleLayout,
    stop: impl Stop,
) -> Result<Vec<u8>> {
    zenbitmaps::encode_pfm_view(
        view(data, w, h, format(layout))?,
        zenbitmaps::PfmOptions::new(),
        stop,
    )
}

#[cfg(feature = "bmp")]
pub fn encode_bmp(
    data: &[u8],
    w: u32,
    h: u32,
    layout: SampleLayout,
    stop: impl Stop,
) -> Result<Vec<u8>> {
    zenbitmaps::encode_bmp_view(
        view(data, w, h, format(layout))?,
        zenbitmaps::BmpRasterOptions::new(),
        stop,
    )
}

#[cfg(feature = "qoi")]
pub fn encode_qoi(
    data: &[u8],
    w: u32,
    h: u32,
    layout: SampleLayout,
    stop: impl Stop,
) -> Result<Vec<u8>> {
    zenbitmaps::encode_qoi_view(view(data, w, h, format(layout))?, stop)
}

#[cfg(feature = "tga")]
pub fn encode_tga(
    data: &[u8],
    w: u32,
    h: u32,
    layout: SampleLayout,
    stop: impl Stop,
) -> Result<Vec<u8>> {
    zenbitmaps::encode_tga_view(
        view(data, w, h, format(layout))?,
        zenbitmaps::TgaCompression::Uncompressed,
        stop,
    )
}

#[cfg(feature = "farbfeld")]
pub fn encode_farbfeld(
    data: &[u8],
    w: u32,
    h: u32,
    layout: SampleLayout,
    stop: impl Stop,
) -> Result<Vec<u8>> {
    zenbitmaps::encode_farbfeld_view(view(data, w, h, format(layout))?, stop)
}

#[cfg(feature = "hdr")]
pub fn encode_hdr(
    data: &[u8],
    w: u32,
    h: u32,
    layout: SampleLayout,
    stop: impl Stop,
) -> Result<Vec<u8>> {
    let format = if layout == SampleLayout::RGB8 {
        PixelFormat::new(layout, ColorSpace::LINEAR_SRGB).unwrap()
    } else {
        format(layout)
    };
    zenbitmaps::encode_hdr_view(
        view(data, w, h, format)?,
        zenbitmaps::HdrWriteOptions::new()
            .with_sample_policy(zenbitmaps::HdrSamplePolicy::Quantize),
        stop,
    )
}
