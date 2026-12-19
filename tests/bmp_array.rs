#![cfg(feature = "bmp")]

use zenbitmaps::{BmpArray, Unstoppable, encode_bmp_array};
use zenpixels::{PixelFormat, PixelView};

#[test]
fn os2_array_keeps_members_and_display_attributes() {
    let format = PixelFormat::RGB8_SRGB;
    let first = [4, 41, 228, 41, 193, 11, 9, 4, 68, 150, 3, 7];
    let second = [136, 74, 54, 8, 36, 85, 62, 73, 190];
    let images = [
        (
            PixelView::from_bytes(&first, 2, 2, &format).unwrap(),
            (0, 0),
        ),
        (
            PixelView::from_bytes(&second, 3, 1, &format).unwrap(),
            (640, 480),
        ),
    ];
    let bytes = encode_bmp_array(&images, Unstoppable).unwrap();
    let array = BmpArray::parse(&bytes, Unstoppable).unwrap();
    assert_eq!(array.entries().len(), 2);
    assert_eq!(array.entries()[0].display_size(), (0, 0));
    assert_eq!(array.entries()[1].display_size(), (640, 480));
    for (index, (image, _)) in images.iter().enumerate() {
        let decoded = array.decode(index, None, Unstoppable).unwrap();
        assert_eq!(decoded.format(), &format);
        assert_eq!(
            decoded.as_view().as_contiguous_bytes(),
            image.as_contiguous_bytes()
        );
    }

    let mut invalid = bytes.clone();
    invalid[6..10].copy_from_slice(&14u32.to_le_bytes());
    assert!(BmpArray::parse(&invalid, Unstoppable).is_err());
    assert!(array.decode(2, None, Unstoppable).is_err());
}
