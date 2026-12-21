//! Replay seed inputs from `fuzz/regression/` through every fuzz target
//! entry point. Shared scaffolding lives in `zen-fuzz-regress`.

#[path = "support/pixels.rs"]
mod pixel_fixtures;

use std::path::Path;
use zenutils_fuzz::RegressionSuite;

/// Lower bound on the replayable seed corpus committed under `fuzz/regression/`.
///
/// `RegressionSuite` treats a missing or empty seed directory as a clean no-op,
/// so an emptied, renamed, or never-checked-out corpus would let this test pass
/// without replaying a single seed. Pinning the floor makes that a loud failure.
/// Raise this when seeds are added; only lower it when deleting seeds on purpose.
const MIN_SEEDS: usize = 5;

/// Count the files `RegressionSuite::run` will actually replay, using its own
/// filters: recurse into subdirectories, skip dotfiles, `*.md` and `*.txt`.
fn replayable_seeds(dir: &Path) -> usize {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    let mut found = 0;
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        if name.starts_with('.') {
            continue;
        }
        if path.is_dir() {
            found += replayable_seeds(&path);
        } else if path.is_file() {
            let lower = name.to_ascii_lowercase();
            if !lower.ends_with(".md") && !lower.ends_with(".txt") {
                found += 1;
            }
        }
    }
    found
}

/// Fail loudly when the corpus this suite exists to replay is not there.
fn assert_corpus_present() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("fuzz/regression");
    let found = replayable_seeds(&dir);
    assert!(
        found >= MIN_SEEDS,
        "{} holds {found} replayable seeds, expected at least {MIN_SEEDS} — \
         the committed regression corpus is missing or was renamed, which would \
         otherwise let this test pass without replaying anything",
        dir.display()
    );
}

#[test]
fn fuzz_regression() {
    assert_corpus_present();
    RegressionSuite::new("fuzz/regression")
        .target("decode", |input| {
            let _ = zenbitmaps::decode(input, enough::Unstoppable);
            #[cfg(feature = "bmp")]
            {
                let _ = zenbitmaps::decode_bmp(
                    input,
                    &zenbitmaps::BmpDecoderConfig::new(),
                    enough::Unstoppable,
                );
            }
            #[cfg(feature = "farbfeld")]
            let _ = zenbitmaps::decode_farbfeld(
                input,
                &zenbitmaps::FarbfeldDecoderConfig::new(),
                enough::Unstoppable,
            );
        })
        .target("roundtrip", |_input| {
            // Mirror the typed encoder paths in fuzz/fuzz_targets/fuzz_roundtrip.rs, INCLUDING the
            // pixel-equality asserts — a bare "does not panic" replay would not
            // catch a lossy roundtrip (e.g. zenbitmaps#10, where 16-bit ASCII
            // PPM decoded to a 6-byte "Rgb8" buffer that `encode_pam` truncated
            // back to 3 bytes). The asserts ARE the regression gate.
            #[cfg(feature = "pnm")]
            {
                use zenbitmaps::decode;
                if let Ok(decoded) = decode(_input, enough::Unstoppable)
                    && let Ok(reencoded) = zenbitmaps::encode_pnm(
                        decoded.as_view(),
                        &zenbitmaps::PnmEncoderConfig::new()
                            .with_variant(zenbitmaps::PnmVariant::Pam),
                        enough::Unstoppable,
                    )
                {
                    let decoded2 = decode(&reencoded, enough::Unstoppable)
                        .expect("re-encoded PAM must decode");
                    assert_eq!(
                        decoded.as_view().as_contiguous_bytes().unwrap(),
                        decoded2.as_view().as_contiguous_bytes().unwrap(),
                        "PNM PAM roundtrip pixel mismatch"
                    );
                    assert_eq!(decoded.width(), decoded2.width());
                    assert_eq!(decoded.height(), decoded2.height());
                }
            }
            #[cfg(feature = "bmp")]
            {
                assert_bmp_roundtrip(_input);
            }
        })
        .run();
}

#[cfg(feature = "bmp")]
fn assert_bmp_roundtrip(input: &[u8]) {
    use zenbitmaps::{
        BmpDecoderConfig, BmpEncoderConfig, bmp::BmpGrayEncoding, decode_bmp, encode_bmp,
    };

    let Ok(decoded) = decode_bmp(input, &BmpDecoderConfig::new(), enough::Unstoppable) else {
        return;
    };
    let Ok(reencoded) = encode_bmp(
        decoded.as_view(),
        &BmpEncoderConfig::new(),
        enough::Unstoppable,
    ) else {
        return;
    };
    let decoded2 = decode_bmp(&reencoded, &BmpDecoderConfig::new(), enough::Unstoppable)
        .expect("re-encoded BMP must decode");

    assert_eq!(decoded.width(), decoded2.width());
    assert_eq!(decoded.height(), decoded2.height());
    let src = decoded.as_view().as_contiguous_bytes().unwrap();
    let dst = decoded2.as_view().as_contiguous_bytes().unwrap();

    if decoded.format().layout().bytes_per_pixel() == 1 {
        assert_eq!(decoded2.format().layout().bytes_per_pixel(), 3);
        assert_eq!(dst.len(), src.len() * 3);
        let (pixels, rem) = dst.as_chunks::<3>();
        assert!(rem.is_empty());
        for (&y, rgb) in src.iter().zip(pixels) {
            assert_eq!(rgb, &[y, y, y], "BMP palette gray roundtrip pixel mismatch");
        }

        let implicit = encode_bmp(
            decoded.as_view(),
            &BmpEncoderConfig::new().with_gray_encoding(BmpGrayEncoding::Implicit),
            enough::Unstoppable,
        )
        .expect("implicit Gray8 BMP encode must succeed");
        let decoded_implicit = decode_bmp(&implicit, &BmpDecoderConfig::new(), enough::Unstoppable)
            .expect("re-encoded implicit Gray8 BMP must decode");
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

#[cfg(feature = "bmp")]
#[test]
fn bmp_implicit_gray8_roundtrip_regression() {
    // Minimal 3x2 8-bit implicit-gray BMP (bfOffBits = 54, biClrUsed = 0):
    // reproduces the fuzz_roundtrip crash where `decode_bmp` returns Gray8,
    // default `encode_bmp` writes an identity RGB palette (decodes as RGB8),
    // and `BmpGrayEncoding::Implicit` roundtrips back to Gray8 byte-for-byte.
    let mut bmp = Vec::with_capacity(54 + 8);
    bmp.extend_from_slice(b"BM");
    bmp.extend_from_slice(&62u32.to_le_bytes()); // file size
    bmp.extend_from_slice(&0u32.to_le_bytes()); // reserved
    bmp.extend_from_slice(&54u32.to_le_bytes()); // bfOffBits (no palette)
    bmp.extend_from_slice(&40u32.to_le_bytes()); // BITMAPINFOHEADER
    bmp.extend_from_slice(&3i32.to_le_bytes()); // width = 3
    bmp.extend_from_slice(&2i32.to_le_bytes()); // height = 2 (bottom-up)
    bmp.extend_from_slice(&1u16.to_le_bytes()); // planes = 1
    bmp.extend_from_slice(&8u16.to_le_bytes()); // bpp = 8
    bmp.extend_from_slice(&0u32.to_le_bytes()); // BI_RGB
    bmp.extend_from_slice(&8u32.to_le_bytes()); // image size (2 * 4-byte padded rows)
    bmp.extend_from_slice(&2835i32.to_le_bytes());
    bmp.extend_from_slice(&2835i32.to_le_bytes());
    bmp.extend_from_slice(&0u32.to_le_bytes()); // biClrUsed = 0 (implicit gray)
    bmp.extend_from_slice(&0u32.to_le_bytes()); // biClrImportant
    bmp.extend_from_slice(&[10, 128, 250, 0]); // bottom row + pad
    bmp.extend_from_slice(&[0, 147, 195, 0]); // top row + pad

    assert_bmp_roundtrip(&bmp);
}
