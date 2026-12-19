#![cfg(feature = "bmp")]

use zenbitmaps::{Unstoppable, decode_bmp_raster, encode_bmp_os2_rle24};
use zenpixels::{PixelFormat, PixelView};

#[test]
fn os2_rle24_reads_both_literal_count_conventions() {
    let pixels = [15, 23, 28, 8, 19, 132, 87, 3, 200];
    let format = PixelFormat::RGB8_SRGB;
    let view = PixelView::from_bytes(&pixels, 3, 1, &format).unwrap();
    let bitmap = encode_bmp_os2_rle24(view, Unstoppable).unwrap();
    assert_eq!(&bitmap[78..80], &[0, 3]);
    assert_eq!(&bitmap[89..], &[0, 0, 1]);
    for count in [3, 9] {
        let mut file = bitmap.clone();
        file[79] = count;
        let image = decode_bmp_raster(&file, None, Unstoppable).unwrap();
        assert_eq!(image.format(), &format);
        assert_eq!(image.as_view().row(0), pixels);
        assert!(decode_bmp_raster(&file[..file.len() - 1], None, Unstoppable).is_err());
    }
}

#[test]
fn os2_rle24_keeps_uneven_rows_and_repeat_orientation() {
    let pixels = [
        [1, 21, 30],
        [12, 25, 77],
        [4, 5, 30],
        [5, 29, 87],
        [57, 136, 58],
        [39, 116, 18],
        [39, 116, 18],
        [39, 116, 18],
        [16, 1, 3],
        [6, 4, 3],
    ];
    let format = PixelFormat::RGB8_SRGB;
    let view = PixelView::from_bytes(pixels.as_flattened(), 5, 2, &format).unwrap();
    let file = encode_bmp_os2_rle24(view, Unstoppable).unwrap();
    assert_eq!(&file[78..82], &[3, 18, 116, 39]);
    let image = decode_bmp_raster(&file, None, Unstoppable).unwrap();
    assert_eq!(
        image.as_view().as_contiguous_bytes().unwrap(),
        pixels.as_flattened()
    );
}
