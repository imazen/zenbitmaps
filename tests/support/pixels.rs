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
use zenbitmaps::{At, CodecError, EncodeJob as _, Encoder as _, SharedPulse, Stop};
use zenbitmaps::{BitmapError, Result};
use zenpixels::{
    AlphaMode, ColorSpace, DiffuseWhite, PixelFormat, PixelView, SampleLayout, WhitePoint,
};

#[cfg(any(
    feature = "pnm",
    feature = "farbfeld",
    feature = "bmp",
    feature = "qoi",
    feature = "tga",
    feature = "hdr"
))]
pub type CodecResult<T> = core::result::Result<T, At<CodecError>>;

pub fn bitmap_error(err: &zenbitmaps::At<zenbitmaps::CodecError>) -> Option<&BitmapError> {
    use zenbitmaps::zencodec::CodecErrorExt as _;
    err.find_cause::<BitmapError>()
}

#[cfg(any(
    feature = "pnm",
    feature = "farbfeld",
    feature = "bmp",
    feature = "qoi",
    feature = "tga",
    feature = "hdr"
))]
pub fn encode_with<C>(
    config: C,
    pixels: PixelView<'_>,
    stop: impl Stop + 'static,
) -> CodecResult<Vec<u8>>
where
    C: zenbitmaps::EncoderConfig<Error = At<CodecError>>,
    C::Job: zenbitmaps::EncodeJob<Error = At<CodecError>>,
    <C::Job as zenbitmaps::EncodeJob>::Enc: zenbitmaps::Encoder<Error = At<CodecError>>,
{
    let pulse = SharedPulse::new(zenbitmaps::zencodec::how_far::StopOnly::new(stop));
    let out = config.job().with_pulse(pulse).encoder()?.encode(pixels)?;
    Ok(out.into_vec())
}

#[cfg(any(
    feature = "pnm",
    feature = "farbfeld",
    feature = "bmp",
    feature = "qoi",
    feature = "tga",
    feature = "hdr"
))]
pub fn decode_with<C>(
    config: C,
    data: &[u8],
    stop: impl Stop + 'static,
) -> CodecResult<zenpixels::PixelBuf>
where
    C: zenbitmaps::DecoderConfig<Error = At<CodecError>>,
    for<'a> C::Job<'a>: zenbitmaps::DecodeJob<'a, Error = At<CodecError>>,
    for<'a> <C::Job<'a> as zenbitmaps::DecodeJob<'a>>::Dec:
        zenbitmaps::Decode<Error = At<CodecError>>,
{
    use std::borrow::Cow;
    use zenbitmaps::{Decode as _, DecodeJob as _};

    let pulse = SharedPulse::new(zenbitmaps::zencodec::how_far::StopOnly::new(stop));
    let out = config
        .job()
        .with_pulse(pulse)
        .decoder(Cow::Borrowed(data), &[])?
        .decode()?;
    Ok(out.into_buffer())
}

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
    stop: impl Stop + 'static,
) -> CodecResult<Vec<u8>> {
    use zenbitmaps::{PnmAlphaPolicy, PnmEncoderConfig, PnmIntegerOptions, PnmVariant};
    let config = PnmEncoderConfig::new()
        .with_variant(PnmVariant::BinaryPpm)
        .with_integer_options(PnmIntegerOptions::new().with_alpha_policy(PnmAlphaPolicy::Discard));
    encode_with(
        config,
        view(data, w, h, format(layout)).map_err(CodecError::of)?,
        stop,
    )
}

#[cfg(feature = "pnm")]
pub fn encode_pgm(
    data: &[u8],
    w: u32,
    h: u32,
    layout: SampleLayout,
    stop: impl Stop + 'static,
) -> CodecResult<Vec<u8>> {
    use zenbitmaps::{
        PnmAlphaPolicy, PnmEncoderConfig, PnmGrayPolicy, PnmIntegerOptions, PnmVariant,
    };
    let config = PnmEncoderConfig::new()
        .with_variant(PnmVariant::BinaryPgm)
        .with_integer_options(
            PnmIntegerOptions::new()
                .with_alpha_policy(PnmAlphaPolicy::Discard)
                .with_gray_policy(PnmGrayPolicy::WeightedLuma),
        );
    encode_with(
        config,
        view(data, w, h, format(layout)).map_err(CodecError::of)?,
        stop,
    )
}

#[cfg(feature = "pnm")]
pub fn encode_pam(
    data: &[u8],
    w: u32,
    h: u32,
    layout: SampleLayout,
    stop: impl Stop + 'static,
) -> CodecResult<Vec<u8>> {
    let config = zenbitmaps::PnmEncoderConfig::new().with_variant(zenbitmaps::PnmVariant::Pam);
    encode_with(
        config,
        view(data, w, h, format(layout)).map_err(CodecError::of)?,
        stop,
    )
}

#[cfg(feature = "pnm")]
pub fn encode_pfm(
    data: &[u8],
    w: u32,
    h: u32,
    layout: SampleLayout,
    stop: impl Stop + 'static,
) -> CodecResult<Vec<u8>> {
    encode_with(
        zenbitmaps::PnmEncoderConfig::new().with_variant(zenbitmaps::PnmVariant::Pfm),
        view(data, w, h, format(layout)).map_err(CodecError::of)?,
        stop,
    )
}

#[cfg(feature = "bmp")]
pub fn encode_bmp(
    data: &[u8],
    w: u32,
    h: u32,
    layout: SampleLayout,
    stop: impl Stop + 'static,
) -> CodecResult<Vec<u8>> {
    encode_with(
        zenbitmaps::BmpEncoderConfig::new(),
        view(data, w, h, format(layout)).map_err(CodecError::of)?,
        stop,
    )
}

#[cfg(feature = "qoi")]
pub fn encode_qoi(
    data: &[u8],
    w: u32,
    h: u32,
    layout: SampleLayout,
    stop: impl Stop + 'static,
) -> CodecResult<Vec<u8>> {
    encode_with(
        zenbitmaps::QoiEncoderConfig::new(),
        view(data, w, h, format(layout)).map_err(CodecError::of)?,
        stop,
    )
}

#[cfg(feature = "tga")]
pub fn encode_tga(
    data: &[u8],
    w: u32,
    h: u32,
    layout: SampleLayout,
    stop: impl Stop + 'static,
) -> CodecResult<Vec<u8>> {
    encode_with(
        zenbitmaps::TgaEncoderConfig::new(),
        view(data, w, h, format(layout)).map_err(CodecError::of)?,
        stop,
    )
}

#[cfg(feature = "farbfeld")]
pub fn encode_farbfeld(
    data: &[u8],
    w: u32,
    h: u32,
    layout: SampleLayout,
    stop: impl Stop + 'static,
) -> CodecResult<Vec<u8>> {
    encode_with(
        zenbitmaps::FarbfeldEncoderConfig::new(),
        view(data, w, h, format(layout)).map_err(CodecError::of)?,
        stop,
    )
}

#[cfg(feature = "hdr")]
pub fn encode_hdr(
    data: &[u8],
    w: u32,
    h: u32,
    layout: SampleLayout,
    stop: impl Stop + 'static,
) -> CodecResult<Vec<u8>> {
    let format = if layout == SampleLayout::RGB8 {
        PixelFormat::new(layout, ColorSpace::LINEAR_SRGB).unwrap()
    } else {
        format(layout)
    };
    let config = zenbitmaps::HdrEncoderConfig::new()
        .with_sample_policy(zenbitmaps::HdrSamplePolicy::Quantize);
    encode_with(
        config,
        view(data, w, h, format).map_err(CodecError::of)?,
        stop,
    )
}
