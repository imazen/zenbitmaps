#![no_main]
use libfuzzer_sys::fuzz_target;
use zenbitmaps::*;

fuzz_target!(|data: &[u8]| {
    // Try PNM decode, then roundtrip
    if let Ok(decoded) = decode(data, enough::Unstoppable) {
        // Re-encode based on layout (we can't know original format, so use PAM which handles all)
        let reencoded = encode_pnm(
            decoded.as_view(),
            &PnmEncoderConfig::new().with_variant(PnmVariant::Pam),
            Unstoppable,
        );

        let Ok(reencoded) = reencoded else { return };
        let Ok(decoded2) = decode(&reencoded, enough::Unstoppable) else {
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
    if let Ok(decoded) = decode_bmp(data, &BmpDecoderConfig::new(), enough::Unstoppable) {
        let reencoded = encode_bmp(decoded.as_view(), &BmpEncoderConfig::new(), Unstoppable);

        let Ok(reencoded) = reencoded else { return };
        let Ok(decoded2) = decode_bmp(&reencoded, &BmpDecoderConfig::new(), enough::Unstoppable)
        else {
            panic!("re-encoded BMP data failed to decode");
        };

        assert_eq!(decoded.width(), decoded2.width());
        assert_eq!(decoded.height(), decoded2.height());
        let src = decoded.as_view().as_contiguous_bytes().unwrap();
        let dst = decoded2.as_view().as_contiguous_bytes().unwrap();

        if decoded.format().layout().bytes_per_pixel() == 1 {
            // Default `BmpGrayEncoding::Palette` emits a 256-entry identity RGB palette,
            // which `decode_bmp` expands back to RGB8 (`[y, y, y]` per gray pixel).
            assert_eq!(
                decoded2.format().layout().bytes_per_pixel(),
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
            let implicit_reencoded = encode_bmp(
                decoded.as_view(),
                &BmpEncoderConfig::new()
                    .with_gray_encoding(zenbitmaps::bmp::BmpGrayEncoding::Implicit),
                Unstoppable,
            )
            .expect("implicit Gray8 BMP encode must succeed");
            let decoded_implicit = decode_bmp(
                &implicit_reencoded,
                &BmpDecoderConfig::new(),
                enough::Unstoppable,
            )
            .expect("re-encoded implicit Gray8 BMP data failed to decode");
            assert_eq!(decoded.format(), decoded_implicit.format());
            assert_eq!(
                src,
                decoded_implicit.as_view().as_contiguous_bytes().unwrap(),
                "BMP implicit gray roundtrip pixel mismatch"
            );
            assert_eq!(decoded.width(), decoded_implicit.width());
            assert_eq!(decoded.height(), decoded_implicit.height());
        } else {
            assert_eq!(src, dst, "BMP roundtrip pixel mismatch");
        }
    }
});
