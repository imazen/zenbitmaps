#![cfg(all(feature = "bmp", feature = "zencodec"))]

use zenbitmaps::BmpEncoderConfig;
use zencodec::ResourceLimits;
use zencodec::encode::{EncodeDeclaration, EncodeJob, EncoderConfig, RowEncoder};
use zenpixels::{PixelFormat, PixelView};

#[test]
fn declared_bmp_frame_is_admitted_before_rows() {
    let declaration = EncodeDeclaration::new(2, 2, PixelFormat::RGB8_SRGB);
    // 2x2 RGB8 retains 12 bytes of input rows and allocates a 70-byte BMP file
    // at finish (54-byte header + two 8-byte padded rows), for an 82-byte peak.
    for cap in [1, 11, 12, 70, 81] {
        let job = || {
            BmpEncoderConfig::new()
                .job()
                .with_limits(ResourceLimits::none().with_max_memory(cap))
        };
        assert!(job().plan_encode(&declaration).is_err());
        assert!(job().row_encoder(&declaration).is_err());
    }

    // Exactly the retained frame + encoded BMP output fits. Multiple strips
    // must retain that same input budget and produce the same bytes as
    // unrestricted one-shot encode.
    let pixels = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12];
    let format = PixelFormat::RGB8_SRGB;
    let view = PixelView::new(&pixels, 2, 2, 6, &format).unwrap();
    let expected = BmpEncoderConfig::new().encode(view).unwrap();
    assert_eq!(expected.data().len(), 70);
    let mut rows = BmpEncoderConfig::new()
        .job()
        .with_limits(ResourceLimits::none().with_max_memory(82))
        .row_encoder(&declaration)
        .unwrap();
    for row in pixels.as_chunks::<6>().0 {
        rows.push_rows(PixelView::new(row, 2, 1, 6, &format).unwrap())
            .unwrap();
    }
    assert_eq!(rows.finish().unwrap().data(), expected.data());
}
