#![no_main]
use libfuzzer_sys::fuzz_target;
use zenbitmaps::*;

fuzz_target!(|data: &[u8]| {
    // Try PNM decode, then roundtrip
    if let Ok(decoded) = decode(data, enough::Unstoppable) {
        // Re-encode based on layout (we can't know original format, so use PAM which handles all)
        let reencoded = PnmEncoderConfig::new()
            .with_variant(PnmVariant::Pam)
            .encode(decoded.as_view());

        let Ok(reencoded) = reencoded else { return };
        let Ok(decoded2) = decode(reencoded.data(), enough::Unstoppable) else {
            panic!("re-encoded PAM data failed to decode");
        };

        assert_eq!(
            decoded.as_view().as_contiguous_bytes().unwrap(),
            decoded2.as_view().as_contiguous_bytes().unwrap(),
            "PNM roundtrip pixel mismatch"
        );
        assert_eq!(decoded.width(), decoded2.width());
        assert_eq!(decoded.height(), decoded2.height());
    }

    // Try BMP decode, then roundtrip
    if let Ok(decoded) = BmpDecoderConfig::new().decode(data) {
        let reencoded = BmpEncoderConfig::new().encode(decoded.pixels());

        let Ok(reencoded) = reencoded else { return };
        let Ok(decoded2) = BmpDecoderConfig::new().decode(reencoded.data()) else {
            panic!("re-encoded BMP data failed to decode");
        };

        assert_eq!(decoded.width(), decoded2.width());
        assert_eq!(decoded.height(), decoded2.height());
        let src = decoded.pixels().as_contiguous_bytes().unwrap();
        let dst = decoded2.pixels().as_contiguous_bytes().unwrap();

        if decoded.pixel_format().layout().bytes_per_pixel() == 1 {
            // Default `BmpGrayEncoding::Palette` emits a 256-entry identity RGB palette,
            // which `BmpDecoderConfig::decode` expands back to RGB8 (`[y, y, y]` per gray pixel).
            assert_eq!(
                decoded2.pixel_format().layout().bytes_per_pixel(),
                3,
                "BMP palette gray roundtrip should decode as RGB8"
            );
            assert_eq!(
                dst.len(),
                src.len() * 3,
                "BMP palette gray roundtrip byte length mismatch"
            );
            let (pixels, rem) = dst.as_chunks::<3>();
            assert!(rem.is_empty());
            for (&y, rgb) in src.iter().zip(pixels) {
                assert_eq!(rgb, &[y, y, y], "BMP palette gray roundtrip pixel mismatch");
            }

            // Explicit `BmpGrayEncoding::Implicit` roundtrips back to Gray8 byte-for-byte.
            let implicit_reencoded = BmpEncoderConfig::new()
                .with_gray_encoding(zenbitmaps::bmp::BmpGrayEncoding::Implicit)
                .encode(decoded.pixels())
                .expect("implicit Gray8 BMP encode must succeed");
            let decoded_implicit = BmpDecoderConfig::new()
                .decode(implicit_reencoded.data())
                .expect("re-encoded implicit Gray8 BMP data failed to decode");
            assert_eq!(decoded.pixel_format(), decoded_implicit.pixel_format());
            assert_eq!(
                src,
                decoded_implicit.pixels().as_contiguous_bytes().unwrap(),
                "BMP implicit gray roundtrip pixel mismatch"
            );
            assert_eq!(decoded.width(), decoded_implicit.width());
            assert_eq!(decoded.height(), decoded_implicit.height());
        } else {
            assert_eq!(src, dst, "BMP roundtrip pixel mismatch");
        }
    }
});
