//! Adapt a pinned historical experiment to either raster API.
//! This module is copied into the generated benchmark crates.

macro_rules! farbfeld_interface {
    ($name:ident, $dependency:ident, raw) => {
        pub(crate) mod $name {
            pub(crate) const TYPED: bool = false;
            pub(crate) use $dependency::{
                BitmapError, PixelLayout, Unstoppable, decode_farbfeld, encode_farbfeld,
            };
        }
    };
    ($name:ident, $dependency:ident, typed) => {
        pub(crate) mod $name {
            pub(crate) const TYPED: bool = true;
            use whereat::ErrorAtExt;
            pub(crate) use $dependency::{BitmapError, Unstoppable};
            use zenpixels::{PixelBuf, PixelFormat, PixelView};

            #[allow(dead_code)]
            #[derive(Clone, Copy)]
            pub(crate) enum PixelLayout {
                Rgba8,
                Rgba16,
                Rgb8,
                Bgra8,
                Bgrx8,
                Bgr8,
                Gray8,
            }

            #[allow(dead_code)]
            pub(crate) fn encode_farbfeld(
                pixels: &[u8],
                w: u32,
                h: u32,
                layout: PixelLayout,
                stop: impl enough::Stop,
            ) -> $dependency::Result<Vec<u8>> {
                use PixelLayout::*;
                let format = match layout {
                    Rgba8 => PixelFormat::RGBA8_SRGB,
                    Rgba16 => PixelFormat::RGBA16_SRGB,
                    Rgb8 => PixelFormat::RGB8_SRGB,
                    Bgra8 => PixelFormat::BGRA8_SRGB,
                    Bgrx8 => PixelFormat::BGRX8_SRGB,
                    Bgr8 => PixelFormat::BGR8_SRGB,
                    Gray8 => PixelFormat::GRAY8_SRGB,
                };
                let view = PixelView::from_bytes(pixels, w, h, format).map_err(|e| {
                    if matches!(e.error(), zenpixels::BufferError::InvalidDimensions) {
                        $dependency::BitmapError::DimensionsTooLarge {
                            width: w,
                            height: h,
                        }
                        .start_at()
                    } else {
                        $dependency::BitmapError::InvalidData(e.to_string()).start_at()
                    }
                })?;
                $dependency::encode_farbfeld_view(view, stop)
            }

            pub(crate) struct Decoded(PixelBuf);

            impl Decoded {
                pub(crate) fn pixels(&self) -> &[u8] {
                    self.0
                        .as_view()
                        .as_contiguous_bytes()
                        .expect("packed farbfeld output")
                }
            }

            #[allow(dead_code)]
            pub(crate) fn decode_farbfeld(
                bytes: &[u8],
                stop: impl enough::Stop,
            ) -> $dependency::Result<Decoded> {
                $dependency::decode_farbfeld_raster(bytes, None, stop).map(Decoded)
            }
        }
    };
    ($name:ident, $dependency:ident, config) => {
        pub(crate) mod $name {
            pub(crate) const TYPED: bool = true;
            use whereat::ErrorAtExt;
            pub(crate) use $dependency::{BitmapError, Unstoppable};
            use zenpixels::{PixelBuf, PixelFormat, PixelView};

            #[allow(dead_code)]
            #[derive(Clone, Copy)]
            pub(crate) enum PixelLayout {
                Rgba8,
                Rgba16,
                Rgb8,
                Bgra8,
                Bgrx8,
                Bgr8,
                Gray8,
            }

            #[allow(dead_code)]
            pub(crate) fn encode_farbfeld(
                pixels: &[u8],
                w: u32,
                h: u32,
                layout: PixelLayout,
                stop: impl enough::Stop,
            ) -> $dependency::Result<Vec<u8>> {
                use PixelLayout::*;
                let format = match layout {
                    Rgba8 => PixelFormat::RGBA8_SRGB,
                    Rgba16 => PixelFormat::RGBA16_SRGB,
                    Rgb8 => PixelFormat::RGB8_SRGB,
                    Bgra8 => PixelFormat::BGRA8_SRGB,
                    Bgrx8 => PixelFormat::BGRX8_SRGB,
                    Bgr8 => PixelFormat::BGR8_SRGB,
                    Gray8 => PixelFormat::GRAY8_SRGB,
                };
                let view = PixelView::from_bytes(pixels, w, h, format).map_err(|e| {
                    if matches!(e.error(), zenpixels::BufferError::InvalidDimensions) {
                        $dependency::BitmapError::DimensionsTooLarge {
                            width: w,
                            height: h,
                        }
                        .start_at()
                    } else {
                        $dependency::BitmapError::InvalidData(e.to_string()).start_at()
                    }
                })?;
                $dependency::encode_farbfeld(
                    view,
                    &$dependency::FarbfeldEncoderConfig::new(),
                    stop,
                )
            }

            pub(crate) struct Decoded(PixelBuf);

            impl Decoded {
                pub(crate) fn pixels(&self) -> &[u8] {
                    self.0
                        .as_view()
                        .as_contiguous_bytes()
                        .expect("packed farbfeld output")
                }
            }

            #[allow(dead_code)]
            pub(crate) fn decode_farbfeld(
                bytes: &[u8],
                stop: impl enough::Stop,
            ) -> $dependency::Result<Decoded> {
                $dependency::decode_farbfeld(
                    bytes,
                    &$dependency::FarbfeldDecoderConfig::new(),
                    stop,
                )
                .map(Decoded)
            }
        }
    };
}
