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

        assert_eq!(
            decoded.as_view().as_contiguous_bytes().unwrap(),
            decoded2.as_view().as_contiguous_bytes().unwrap(),
            "BMP roundtrip pixel mismatch"
        );
        assert_eq!(decoded.width(), decoded2.width());
        assert_eq!(decoded.height(), decoded2.height());
    }
});
