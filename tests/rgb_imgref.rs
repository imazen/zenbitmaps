#![cfg(any(feature = "pnm", feature = "bmp"))]
#![cfg(feature = "imgref")]

#[path = "support/pixels.rs"]
mod pixel_fixtures;

use enough::Unstoppable;
use zenbitmaps::*;
#[cfg(feature = "pnm")]
use zenpixels::{ColorSpace, PixelView, PixelViewMut};

#[cfg(feature = "pnm")]
#[test]
fn ppm_pixels_roundtrip() {
    let pixels = vec![
        RGB8::new(255, 0, 0),
        RGB8::new(0, 255, 0),
        RGB8::new(0, 0, 255),
        RGB8::new(128, 128, 128),
    ];
    let encoded = encode_pnm(
        PixelView::from_pixels_with_color(&pixels, 2, 2, ColorSpace::SRGB).unwrap(),
        &PnmEncoderConfig::new().with_variant(PnmVariant::BinaryPpm),
        Unstoppable,
    )
    .unwrap();
    let decoded = decode(&encoded, Unstoppable).unwrap().into_owned().unwrap();
    assert_eq!((decoded.width(), decoded.height()), (2, 2));
    let decoded = decoded.into_vec::<RGB8>().unwrap();
    assert_eq!(decoded, pixels);
}

#[cfg(feature = "pnm")]
#[test]
fn pam_rgba_pixels_roundtrip() {
    let pixels = vec![RGBA8::new(255, 0, 0, 255), RGBA8::new(0, 255, 0, 128)];
    let encoded = encode_pnm(
        PixelView::from_pixels_with_color(&pixels, 2, 1, ColorSpace::SRGB_ALPHA).unwrap(),
        &PnmEncoderConfig::new().with_variant(PnmVariant::Pam),
        Unstoppable,
    )
    .unwrap();
    let decoded = decode(&encoded, Unstoppable).unwrap().into_owned().unwrap();
    assert_eq!((decoded.width(), decoded.height()), (2, 1));
    let decoded = decoded.into_vec::<RGBA8>().unwrap();
    assert_eq!(decoded, pixels);
}

#[cfg(feature = "pnm")]
#[test]
fn imgvec_roundtrip() {
    let img = imgref::ImgVec::new(
        vec![
            RGB8::new(10, 20, 30),
            RGB8::new(40, 50, 60),
            RGB8::new(70, 80, 90),
            RGB8::new(100, 110, 120),
        ],
        2,
        2,
    );
    let encoded = encode_pnm(
        PixelView::from_imgref(img.as_ref(), ColorSpace::SRGB).unwrap(),
        &PnmEncoderConfig::new().with_variant(PnmVariant::BinaryPpm),
        Unstoppable,
    )
    .unwrap();
    let decoded = decode(&encoded, Unstoppable)
        .unwrap()
        .into_owned()
        .unwrap()
        .into_imgvec::<RGB8>()
        .unwrap();
    assert_eq!(decoded.width(), 2);
    assert_eq!(decoded.height(), 2);
    assert_eq!(decoded.buf(), img.buf());
}

#[cfg(feature = "pnm")]
#[test]
fn decode_into_matching_dims() {
    let pixels = vec![RGB8::new(255, 0, 0); 6];
    let encoded = encode_pnm(
        PixelView::from_pixels_with_color(&pixels, 3, 2, ColorSpace::SRGB).unwrap(),
        &PnmEncoderConfig::new().with_variant(PnmVariant::BinaryPpm),
        Unstoppable,
    )
    .unwrap();

    let mut output = imgref::ImgVec::new(vec![RGB8::new(0, 0, 0); 6], 3, 2);
    decode_into(
        &encoded,
        PixelViewMut::from_imgref_mut(output.as_mut(), ColorSpace::SRGB).unwrap(),
        Unstoppable,
    )
    .unwrap();
    assert_eq!(output.buf(), &pixels);
}

#[cfg(feature = "pnm")]
#[test]
fn decode_into_dimension_mismatch() {
    let pixels = vec![RGB8::new(255, 0, 0); 4];
    let encoded = encode_pnm(
        PixelView::from_pixels_with_color(&pixels, 2, 2, ColorSpace::SRGB).unwrap(),
        &PnmEncoderConfig::new().with_variant(PnmVariant::BinaryPpm),
        Unstoppable,
    )
    .unwrap();

    let mut output = imgref::ImgVec::new(vec![RGB8::new(0, 0, 0); 6], 3, 2);
    assert!(
        decode_into(
            &encoded,
            PixelViewMut::from_imgref_mut(output.as_mut(), ColorSpace::SRGB).unwrap(),
            Unstoppable
        )
        .is_err()
    );
}

#[cfg(feature = "pnm")]
#[test]
fn decode_into_layout_mismatch() {
    let pixels = vec![RGB8::new(255, 0, 0); 4];
    let encoded = encode_pnm(
        PixelView::from_pixels_with_color(&pixels, 2, 2, ColorSpace::SRGB).unwrap(),
        &PnmEncoderConfig::new().with_variant(PnmVariant::BinaryPpm),
        Unstoppable,
    )
    .unwrap();

    let mut output = imgref::ImgVec::new(vec![RGBA8::new(0, 0, 0, 0); 4], 2, 2);
    assert!(
        decode_into(
            &encoded,
            PixelViewMut::from_imgref_mut(output.as_mut(), ColorSpace::SRGB_ALPHA).unwrap(),
            Unstoppable
        )
        .is_err()
    );
}

#[cfg(feature = "pnm")]
#[test]
fn strided_imgref_encode() {
    // Create a 4x3 image and take a 2x2 sub_image (which will have stride=4)
    let buf = vec![
        RGB8::new(1, 2, 3),
        RGB8::new(4, 5, 6),
        RGB8::new(0, 0, 0),
        RGB8::new(0, 0, 0),
        RGB8::new(7, 8, 9),
        RGB8::new(10, 11, 12),
        RGB8::new(0, 0, 0),
        RGB8::new(0, 0, 0),
        RGB8::new(0, 0, 0),
        RGB8::new(0, 0, 0),
        RGB8::new(0, 0, 0),
        RGB8::new(0, 0, 0),
    ];
    let full = imgref::ImgVec::new(buf, 4, 3);
    let sub = full.as_ref().sub_image(0, 0, 2, 2);

    let encoded = encode_pnm(
        PixelView::from_imgref(sub, ColorSpace::SRGB).unwrap(),
        &PnmEncoderConfig::new().with_variant(PnmVariant::BinaryPpm),
        Unstoppable,
    )
    .unwrap();
    let decoded = decode(&encoded, Unstoppable).unwrap().into_owned().unwrap();
    assert_eq!((decoded.width(), decoded.height()), (2, 2));
    let decoded = decoded.into_vec::<RGB8>().unwrap();
    assert_eq!(
        decoded,
        vec![
            RGB8::new(1, 2, 3),
            RGB8::new(4, 5, 6),
            RGB8::new(7, 8, 9),
            RGB8::new(10, 11, 12),
        ]
    );
}

#[cfg(feature = "pnm")]
#[test]
fn strided_decode_into() {
    let pixels = vec![
        RGB8::new(1, 1, 1),
        RGB8::new(2, 2, 2),
        RGB8::new(3, 3, 3),
        RGB8::new(4, 4, 4),
    ];
    let encoded = encode_pnm(
        PixelView::from_pixels_with_color(&pixels, 2, 2, ColorSpace::SRGB).unwrap(),
        &PnmEncoderConfig::new().with_variant(PnmVariant::BinaryPpm),
        Unstoppable,
    )
    .unwrap();

    // Create a 4x3 buffer and decode into a 2x2 sub_image
    let buf = vec![RGB8::new(0, 0, 0); 12];
    let mut full = imgref::ImgVec::new(buf, 4, 3);
    let mut as_mut = full.as_mut();
    let sub = as_mut.sub_image_mut(0, 0, 2, 2);
    decode_into(
        &encoded,
        PixelViewMut::from_imgref_mut(sub, ColorSpace::SRGB).unwrap(),
        Unstoppable,
    )
    .unwrap();
    #[allow(clippy::drop_non_drop)] // ends the mutable borrow of `full`
    drop(as_mut);
    let buf = full.into_buf();

    // Check that the 2x2 region was filled (stride=4)
    assert_eq!(buf[0], RGB8::new(1, 1, 1));
    assert_eq!(buf[1], RGB8::new(2, 2, 2));
    assert_eq!(buf[2], RGB8::new(0, 0, 0)); // padding
    assert_eq!(buf[4], RGB8::new(3, 3, 3));
    assert_eq!(buf[5], RGB8::new(4, 4, 4));
    assert_eq!(buf[6], RGB8::new(0, 0, 0)); // padding
}

#[cfg(feature = "pnm")]
#[test]
fn decode_output_as_pixels() {
    let pixels = vec![RGB8::new(100, 200, 50); 4];
    let encoded = encode_pnm(
        PixelView::from_pixels_with_color(&pixels, 2, 2, ColorSpace::SRGB).unwrap(),
        &PnmEncoderConfig::new().with_variant(PnmVariant::BinaryPpm),
        Unstoppable,
    )
    .unwrap();
    let decoded = decode(&encoded, Unstoppable).unwrap();
    let typed: &[RGB8] = decoded.as_view().row_as(0).unwrap();
    assert_eq!(typed.len(), 2);
    assert_eq!(decoded.as_view().row_as::<RGB8>(1).unwrap().len(), 2);
    assert_eq!(typed[0], RGB8::new(100, 200, 50));
}

#[cfg(feature = "pnm")]
#[test]
fn decode_output_to_imgvec() {
    let pixels = vec![RGB8::new(1, 2, 3), RGB8::new(4, 5, 6)];
    let encoded = encode_pnm(
        PixelView::from_pixels_with_color(&pixels, 2, 1, ColorSpace::SRGB).unwrap(),
        &PnmEncoderConfig::new().with_variant(PnmVariant::BinaryPpm),
        Unstoppable,
    )
    .unwrap();
    let decoded = decode(&encoded, Unstoppable).unwrap();
    let img = decoded.into_owned().unwrap().into_imgvec::<RGB8>().unwrap();
    assert_eq!(img.width(), 2);
    assert_eq!(img.height(), 1);
    assert_eq!(img.buf(), &pixels);
}

#[cfg(feature = "pnm")]
#[test]
fn as_imgref_zero_copy_pnm() {
    let pixels = vec![RGB8::new(10, 20, 30), RGB8::new(40, 50, 60)];
    let encoded = encode_pnm(
        PixelView::from_pixels_with_color(&pixels, 2, 1, ColorSpace::SRGB).unwrap(),
        &PnmEncoderConfig::new().with_variant(PnmVariant::BinaryPpm),
        Unstoppable,
    )
    .unwrap();
    let decoded = decode(&encoded, Unstoppable).unwrap();
    assert!(decoded.is_borrowed(), "PPM should be zero-copy");
    let imgref = decoded.as_view().as_imgref::<RGB8>().unwrap();
    assert_eq!(imgref.width(), 2);
    assert_eq!(imgref.height(), 1);
    assert_eq!(imgref.buf()[0], RGB8::new(10, 20, 30));
    assert_eq!(imgref.buf()[1], RGB8::new(40, 50, 60));
}

#[cfg(feature = "bmp")]
#[test]
fn as_imgref_owned_bmp() {
    let pixels = [RGB8::new(255, 0, 0), RGB8::new(0, 255, 0)];
    use rgb::ComponentBytes;
    let encoded = crate::pixel_fixtures::encode_bmp(
        pixels.as_bytes(),
        2,
        1,
        zenpixels::SampleLayout::RGB8,
        Unstoppable,
    )
    .unwrap();
    let decoded = decode_bmp(&encoded, &BmpDecoderConfig::new(), Unstoppable).unwrap();
    let decoded: zenpixels::PixelBuf = decoded;
    let imgref = decoded.as_view().as_imgref::<RGB8>().unwrap();
    assert_eq!(imgref.width(), 2);
    assert_eq!(imgref.height(), 1);
    assert_eq!(imgref.buf()[0], RGB8::new(255, 0, 0));
    assert_eq!(imgref.buf()[1], RGB8::new(0, 255, 0));
}

#[cfg(feature = "pnm")]
#[test]
fn as_imgref_layout_mismatch() {
    let pixels = vec![RGB8::new(1, 2, 3)];
    let encoded = encode_pnm(
        PixelView::from_pixels_with_color(&pixels, 1, 1, ColorSpace::SRGB).unwrap(),
        &PnmEncoderConfig::new().with_variant(PnmVariant::BinaryPpm),
        Unstoppable,
    )
    .unwrap();
    let decoded = decode(&encoded, Unstoppable).unwrap();
    let result = decoded.as_view().as_imgref::<RGBA8>();
    assert!(result.is_err());
}
