use zenbitmaps::{ImageFormat, Unstoppable, decode, detect_format};

const PGM: &[u8] = b"P5\n1 1\n255\n\x7f";
const FARBFELD: &[u8] = b"farbfeld\0\0\0\x01\0\0\0\x01\x12\x34\x56\x78\x9a\xbc\xde\xf0";

#[test]
fn pnm_detection_and_feature_dispatch() {
    assert_eq!(detect_format(PGM), Some(ImageFormat::Pnm));
    #[cfg(feature = "pnm")]
    assert_eq!(
        decode(PGM, Unstoppable)
            .unwrap()
            .as_view()
            .as_contiguous_bytes()
            .unwrap(),
        &[127]
    );
    #[cfg(not(feature = "pnm"))]
    requires_feature(PGM, "pnm");
}

#[test]
fn farbfeld_detection_and_feature_dispatch() {
    assert_eq!(detect_format(FARBFELD), Some(ImageFormat::Farbfeld));
    #[cfg(feature = "farbfeld")]
    assert_eq!(
        decode(FARBFELD, Unstoppable)
            .unwrap()
            .as_view()
            .as_contiguous_bytes()
            .unwrap(),
        [0x1234u16, 0x5678, 0x9abc, 0xdef0]
            .map(u16::to_ne_bytes)
            .as_flattened(),
    );
    #[cfg(not(feature = "farbfeld"))]
    requires_feature(FARBFELD, "farbfeld");
}

#[cfg(not(all(feature = "pnm", feature = "farbfeld")))]
fn requires_feature(data: &[u8], feature: &str) {
    let error = decode(data, Unstoppable).unwrap_err();
    match error.error() {
        zenbitmaps::BitmapError::UnsupportedVariant(actual, message) => {
            assert_eq!(*actual, zenbitmaps::UnsupportedKind::Type);
            assert!(message.contains(feature), "{message}");
        }
        other => panic!("expected a feature error for {feature}, got {other:?}"),
    }
}
