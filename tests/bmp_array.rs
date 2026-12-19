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

#[test]
fn os2_array_bounds_implicit_palettes_by_the_next_header() {
    let mut bytes = Vec::new();
    for (next, raster) in [(46u32, 92u32), (0, 96)] {
        bytes.extend_from_slice(b"BA");
        bytes.extend_from_slice(&40u32.to_le_bytes());
        bytes.extend_from_slice(&next.to_le_bytes());
        bytes.extend_from_slice(&[0; 4]);
        bytes.extend_from_slice(b"BM");
        bytes.extend_from_slice(&26u32.to_le_bytes());
        bytes.extend_from_slice(&[0; 4]);
        bytes.extend_from_slice(&raster.to_le_bytes());
        bytes.extend_from_slice(&12u32.to_le_bytes());
        bytes.extend_from_slice(&[2, 0, 1, 0, 1, 0, 8, 0]);
        bytes.extend_from_slice(&[30, 20, 10, 60, 50, 40]);
    }
    bytes.extend_from_slice(&[0, 1, 0, 0, 1, 0, 0, 0]);
    let array = BmpArray::parse(&bytes, Unstoppable).unwrap();
    for (index, expected) in [[10, 20, 30, 40, 50, 60], [40, 50, 60, 10, 20, 30]]
        .into_iter()
        .enumerate()
    {
        assert_eq!(
            array.decode(index, None, Unstoppable).unwrap().row(0),
            expected
        );
    }
}
