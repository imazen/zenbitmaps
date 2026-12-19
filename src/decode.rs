use alloc::borrow::Cow;
#[cfg(any(
    feature = "pnm",
    feature = "farbfeld",
    feature = "bmp",
    feature = "qoi",
    feature = "tga",
    feature = "hdr"
))]
use alloc::vec::Vec;
use zenpixels::{BufferError, PixelBuf, PixelFormat, PixelView};

#[cfg(feature = "rgb")]
use rgb::AsPixels as _;
#[cfg(feature = "rgb")]
use whereat::at;

use crate::pixel::PixelLayout;

#[cfg(any(feature = "pnm", feature = "bmp", feature = "qoi", feature = "hdr"))]
pub(crate) fn buffer_error(error: whereat::At<BufferError>) -> crate::At<crate::BitmapError> {
    let detail = alloc::format!("{error}");
    whereat::at!(match error.error() {
        BufferError::AllocationFailed => crate::BitmapError::OutOfMemory(detail),
        _ => crate::BitmapError::InvalidData(detail),
    })
}

/// Decoded image output. Pixels may be borrowed (zero-copy) or owned.
#[derive(Clone, Debug)]
pub struct DecodeOutput<'a> {
    pixels: Cow<'a, [u8]>,
    format: Option<PixelFormat>,
    pub width: u32,
    pub height: u32,
    pub layout: PixelLayout,
}

impl<'a> DecodeOutput<'a> {
    /// Access the pixel data.
    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }

    /// Format and color interpretation of the decoded samples.
    pub fn pixel_format(&self) -> PixelFormat {
        let format = self.layout.default_format();
        self.format
            .as_ref()
            .filter(|stored| stored.layout() == format.layout())
            .cloned()
            .unwrap_or(format)
    }

    /// Borrow the decoded samples as a tightly packed zenpixels raster.
    /// Multi-byte samples require naturally aligned storage. On an alignment
    /// error, [`Self::into_pixel_buf`] copies the bytes into aligned storage.
    pub fn as_pixel_view(&self) -> Result<PixelView<'_>, whereat::At<BufferError>> {
        PixelView::from_bytes(self.pixels(), self.width, self.height, self.pixel_format())
    }

    /// Take ownership as a zenpixels raster. Borrowed or misaligned bytes are copied.
    pub fn into_pixel_buf(self) -> Result<PixelBuf, whereat::At<BufferError>> {
        let format = self.pixel_format();
        PixelBuf::from_bytes(self.pixels.into_owned(), self.width, self.height, format)
    }

    #[cfg(any(
        feature = "pnm",
        feature = "bmp",
        feature = "qoi",
        feature = "tga",
        feature = "hdr"
    ))]
    pub(crate) fn with_pixel_format(mut self, format: PixelFormat) -> Self {
        self.format = Some(format);
        self
    }

    #[cfg(all(
        feature = "zencodec",
        any(
            feature = "pnm",
            feature = "farbfeld",
            feature = "bmp",
            feature = "qoi",
            feature = "tga"
        )
    ))]
    pub(crate) fn into_pixel_bytes(self) -> Vec<u8> {
        self.pixels.into_owned()
    }

    /// Take ownership of the pixel data (copies if borrowed).
    pub fn into_owned(self) -> DecodeOutput<'static> {
        DecodeOutput {
            pixels: Cow::Owned(self.pixels.into_owned()),
            format: self.format,
            width: self.width,
            height: self.height,
            layout: self.layout,
        }
    }

    /// Whether the pixel data is borrowed (zero-copy from input).
    pub fn is_borrowed(&self) -> bool {
        matches!(self.pixels, Cow::Borrowed(_))
    }

    #[cfg(feature = "pnm")]
    pub(crate) fn borrowed(data: &'a [u8], width: u32, height: u32, layout: PixelLayout) -> Self {
        Self {
            pixels: Cow::Borrowed(data),
            format: None,
            width,
            height,
            layout,
        }
    }

    #[cfg(any(
        feature = "pnm",
        feature = "farbfeld",
        feature = "bmp",
        feature = "qoi",
        feature = "tga",
        feature = "hdr"
    ))]
    pub(crate) fn owned(data: Vec<u8>, width: u32, height: u32, layout: PixelLayout) -> Self {
        Self {
            pixels: Cow::Owned(data),
            format: None,
            width,
            height,
            layout,
        }
    }

    /// Reinterpret pixel data as typed pixel slice.
    ///
    /// Returns [`crate::BitmapError::LayoutMismatch`] if the pixel layout doesn't match `P`.
    #[cfg(feature = "rgb")]
    pub fn as_pixels<P: crate::DecodePixel>(&self) -> crate::Result<&[P]>
    where
        [u8]: rgb::AsPixels<P>,
    {
        if !self.layout.is_memory_compatible(P::layout()) {
            return Err(at!(crate::BitmapError::LayoutMismatch {
                expected: P::layout(),
                actual: self.layout,
            }));
        }
        Ok(self.pixels().as_pixels())
    }

    /// Zero-copy view as an [`imgref::ImgRef`] of typed pixels.
    ///
    /// No allocation or copy — the returned `ImgRef` borrows directly from
    /// this `DecodeOutput`'s pixel buffer. Works for both borrowed (PNM) and
    /// owned (BMP, farbfeld) data.
    ///
    /// Returns [`crate::BitmapError::LayoutMismatch`] if the pixel layout doesn't match `P`.
    #[cfg(feature = "imgref")]
    pub fn as_imgref<P: crate::DecodePixel>(&self) -> crate::Result<imgref::ImgRef<'_, P>>
    where
        [u8]: rgb::AsPixels<P>,
    {
        let pixels: &[P] = self.as_pixels()?;
        Ok(imgref::ImgRef::new(
            pixels,
            self.width as usize,
            self.height as usize,
        ))
    }

    /// Convert to an [`imgref::ImgVec`] of typed pixels.
    ///
    /// Returns [`crate::BitmapError::LayoutMismatch`] if the pixel layout doesn't match `P`.
    #[cfg(feature = "imgref")]
    pub fn to_imgvec<P: crate::DecodePixel>(&self) -> crate::Result<imgref::ImgVec<P>>
    where
        [u8]: rgb::AsPixels<P>,
    {
        let pixels: &[P] = self.as_pixels()?;
        Ok(imgref::ImgVec::new(
            pixels.to_vec(),
            self.width as usize,
            self.height as usize,
        ))
    }
}
