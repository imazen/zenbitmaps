#[cfg(any(
    feature = "pnm",
    feature = "farbfeld",
    feature = "bmp",
    feature = "qoi",
    feature = "tga",
    feature = "hdr"
))]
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
use zenpixels::BufferError;
#[cfg(any(
    feature = "pnm",
    feature = "farbfeld",
    feature = "bmp",
    feature = "qoi",
    feature = "tga",
    feature = "hdr"
))]
use zenpixels::{PixelBuf, PixelCow, PixelFormat, PixelView};

#[cfg(any(
    feature = "pnm",
    feature = "farbfeld",
    feature = "bmp",
    feature = "qoi",
    feature = "tga",
    feature = "hdr"
))]
use crate::pixel::PixelLayout;

pub(crate) fn buffer_error(error: whereat::At<BufferError>) -> crate::At<crate::BitmapError> {
    let detail = alloc::format!("{error}");
    whereat::at!(match error.error() {
        BufferError::AllocationFailed => crate::BitmapError::OutOfMemory(detail),
        _ => crate::BitmapError::InvalidData(detail),
    })
}

/// Decoded image output. Pixels may be borrowed (zero-copy) or owned.
#[cfg(any(
    feature = "pnm",
    feature = "farbfeld",
    feature = "bmp",
    feature = "qoi",
    feature = "tga",
    feature = "hdr"
))]
#[derive(Clone, Debug)]
pub(crate) struct DecodeOutput<'a> {
    pixels: Cow<'a, [u8]>,
    format: Option<PixelFormat>,
    pub width: u32,
    pub height: u32,
    pub layout: PixelLayout,
}

#[cfg(any(
    feature = "pnm",
    feature = "farbfeld",
    feature = "bmp",
    feature = "qoi",
    feature = "tga",
    feature = "hdr"
))]
impl<'a> DecodeOutput<'a> {
    /// Access the pixel data.
    #[cfg(any(
        all(test, feature = "bmp"),
        all(
            feature = "zencodec",
            any(
                feature = "pnm",
                feature = "farbfeld",
                feature = "bmp",
                feature = "qoi",
                feature = "tga"
            )
        )
    ))]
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

    pub(crate) fn into_pixel_cow(self) -> crate::Result<PixelCow<'a>> {
        let format = self.pixel_format();
        match self.pixels {
            // Only byte-aligned formats borrow the on-disk bytes.
            Cow::Borrowed(bytes) => PixelView::from_bytes(bytes, self.width, self.height, format)
                .map(PixelCow::Borrowed)
                .map_err(buffer_error),
            Cow::Owned(bytes) => PixelBuf::from_bytes(bytes, self.width, self.height, format)
                .map(PixelCow::Owned)
                .map_err(buffer_error),
        }
    }

    /// Take ownership as a zenpixels raster. Borrowed or misaligned bytes are copied.
    #[cfg(any(
        all(feature = "pnm", feature = "zencodec"),
        feature = "farbfeld",
        feature = "bmp",
        feature = "qoi",
        feature = "tga",
        feature = "hdr",
    ))]
    #[cfg(any(
        test,
        feature = "bmp",
        feature = "farbfeld",
        feature = "qoi",
        feature = "tga",
        feature = "ico",
        all(feature = "zencodec", feature = "pnm"),
    ))]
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
}
