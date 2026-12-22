#[path = "support/pixels.rs"]
mod pixel_fixtures;

use enough::Unstoppable;
use zenbitmaps::*;

#[cfg(feature = "pnm")]
fn encode_pnm(
    view: zenpixels::PixelView<'_>,
    cfg: &PnmEncoderConfig,
    stop: impl Stop + 'static,
) -> crate::pixel_fixtures::CodecResult<Vec<u8>> {
    crate::pixel_fixtures::encode_with(cfg.clone(), view, stop)
}

#[cfg(feature = "bmp")]
fn encode_bmp(
    view: zenpixels::PixelView<'_>,
    cfg: &BmpEncoderConfig,
    stop: impl Stop + 'static,
) -> crate::pixel_fixtures::CodecResult<Vec<u8>> {
    crate::pixel_fixtures::encode_with(cfg.clone(), view, stop)
}

#[cfg(feature = "bmp")]
fn decode_bmp(
    data: &[u8],
    cfg: &BmpDecoderConfig,
    stop: impl Stop + 'static,
) -> crate::pixel_fixtures::CodecResult<zenpixels::PixelBuf> {
    crate::pixel_fixtures::decode_with(cfg.clone(), data, stop)
}

#[cfg(feature = "farbfeld")]
fn decode_farbfeld(
    data: &[u8],
    cfg: &FarbfeldDecoderConfig,
    stop: impl Stop + 'static,
) -> crate::pixel_fixtures::CodecResult<zenpixels::PixelBuf> {
    crate::pixel_fixtures::decode_with(cfg.clone(), data, stop)
}

#[cfg(feature = "qoi")]
fn decode_qoi(
    data: &[u8],
    cfg: &QoiDecoderConfig,
    stop: impl Stop + 'static,
) -> crate::pixel_fixtures::CodecResult<zenpixels::PixelBuf> {
    crate::pixel_fixtures::decode_with(cfg.clone(), data, stop)
}

#[cfg(feature = "tga")]
fn decode_tga(
    data: &[u8],
    cfg: &TgaDecoderConfig,
    stop: impl Stop + 'static,
) -> crate::pixel_fixtures::CodecResult<zenpixels::PixelBuf> {
    crate::pixel_fixtures::decode_with(cfg.clone(), data, stop)
}

#[cfg(feature = "hdr")]
fn decode_hdr(
    data: &[u8],
    cfg: &HdrDecoderConfig,
    stop: impl Stop + 'static,
) -> crate::pixel_fixtures::CodecResult<zenpixels::PixelBuf> {
    crate::pixel_fixtures::decode_with(cfg.clone(), data, stop)
}

#[cfg(feature = "pnm")]
#[test]
fn ppm_roundtrip_rgb8() {
    let w = 4;
    let h = 3;
    let mut pixels = vec![0u8; w * h * 3];
    for y in 0..h {
        for x in 0..w {
            let off = (y * w + x) * 3;
            if (x + y) % 2 == 0 {
                pixels[off] = 255;
                pixels[off + 1] = 0;
                pixels[off + 2] = 128;
            } else {
                pixels[off] = 0;
                pixels[off + 1] = 200;
                pixels[off + 2] = 50;
            }
        }
    }

    let encoded = crate::pixel_fixtures::encode_ppm(
        &pixels,
        w as u32,
        h as u32,
        zenpixels::SampleLayout::RGB8,
        Unstoppable,
    )
    .unwrap();
    let decoded = decode(&encoded, Unstoppable).unwrap();
    assert_eq!(decoded.width(), w as u32);
    assert_eq!(decoded.height(), h as u32);
    assert_eq!(decoded.format().layout(), zenpixels::SampleLayout::RGB8);
    assert_eq!(
        decoded.as_view().as_contiguous_bytes().unwrap(),
        &pixels[..]
    );
    assert!(decoded.is_borrowed(), "PPM decode should be zero-copy");
}

// ── P1 (ASCII PBM) ──────────────────────────────────────────────────

#[cfg(feature = "pnm")]
#[test]
fn p1_ascii_pbm_2x2() {
    let data = b"P1\n2 2\n1 0\n0 1\n";
    let decoded = decode(data, Unstoppable).unwrap();
    assert_eq!(decoded.width(), 2);
    assert_eq!(decoded.height(), 2);
    assert_eq!(decoded.format().layout(), zenpixels::SampleLayout::GRAY8);
    // 1=black(0), 0=white(255)
    assert_eq!(
        decoded.as_view().as_contiguous_bytes().unwrap(),
        &[0, 255, 255, 0]
    );
}

#[cfg(feature = "pnm")]
#[test]
fn p1_ascii_pbm_with_comments() {
    let data = b"P1\n# comment\n3 1\n1 0 1\n";
    let decoded = decode(data, Unstoppable).unwrap();
    assert_eq!(
        decoded.as_view().as_contiguous_bytes().unwrap(),
        &[0, 255, 0]
    );
}

#[cfg(feature = "pnm")]
#[test]
fn p1_ascii_pbm_1x1() {
    let data = b"P1\n1 1\n0\n";
    let decoded = decode(data, Unstoppable).unwrap();
    assert_eq!(decoded.as_view().as_contiguous_bytes().unwrap(), &[255]);
}

// ── P2 (ASCII PGM) ──────────────────────────────────────────────────

#[cfg(feature = "pnm")]
#[test]
fn p2_ascii_pgm_3x2() {
    let data = b"P2\n3 2\n255\n0 128 255\n64 192 32\n";
    let decoded = decode(data, Unstoppable).unwrap();
    assert_eq!(decoded.width(), 3);
    assert_eq!(decoded.height(), 2);
    assert_eq!(decoded.format().layout(), zenpixels::SampleLayout::GRAY8);
    assert_eq!(
        decoded.as_view().as_contiguous_bytes().unwrap(),
        &[0, 128, 255, 64, 192, 32]
    );
}

#[cfg(feature = "pnm")]
#[test]
fn p2_ascii_pgm_maxval_scaling() {
    // maxval=15, values scale: 0→0, 8→136, 15→255
    let data = b"P2\n3 1\n15\n0 8 15\n";
    let decoded = decode(data, Unstoppable).unwrap();
    assert_eq!(decoded.as_view().as_contiguous_bytes().unwrap()[0], 0);
    assert!(
        decoded.as_view().as_contiguous_bytes().unwrap()[1] > 120
            && decoded.as_view().as_contiguous_bytes().unwrap()[1] < 150
    ); // ~136
    assert_eq!(decoded.as_view().as_contiguous_bytes().unwrap()[2], 255);
}

#[cfg(feature = "pnm")]
#[test]
fn p2_ascii_pgm_with_comments() {
    let data = b"P2\n# A comment\n2 1\n# maxval\n255\n100 200\n";
    let decoded = decode(data, Unstoppable).unwrap();
    assert_eq!(
        decoded.as_view().as_contiguous_bytes().unwrap(),
        &[100, 200]
    );
}

// ── P3 (ASCII PPM) ──────────────────────────────────────────────────

#[cfg(feature = "pnm")]
#[test]
fn p3_ascii_ppm_2x1() {
    let data = b"P3\n2 1\n255\n255 0 0 0 255 0\n";
    let decoded = decode(data, Unstoppable).unwrap();
    assert_eq!(decoded.width(), 2);
    assert_eq!(decoded.height(), 1);
    assert_eq!(decoded.format().layout(), zenpixels::SampleLayout::RGB8);
    assert_eq!(
        decoded.as_view().as_contiguous_bytes().unwrap(),
        &[255, 0, 0, 0, 255, 0]
    );
}

#[cfg(feature = "pnm")]
#[test]
fn p3_ascii_ppm_multiline() {
    // Values can span multiple lines
    let data = b"P3\n1 2\n255\n10\n20\n30\n40\n50\n60\n";
    let decoded = decode(data, Unstoppable).unwrap();
    assert_eq!(
        decoded.as_view().as_contiguous_bytes().unwrap(),
        &[10, 20, 30, 40, 50, 60]
    );
}

#[cfg(feature = "pnm")]
#[test]
fn p3_ascii_ppm_maxval_scaling() {
    let data = b"P3\n1 1\n100\n50 100 0\n";
    let decoded = decode(data, Unstoppable).unwrap();
    // 50/100*255 ≈ 128, 100/100*255 = 255, 0/100*255 = 0
    assert!(
        decoded.as_view().as_contiguous_bytes().unwrap()[0] > 125
            && decoded.as_view().as_contiguous_bytes().unwrap()[0] < 131
    );
    assert_eq!(decoded.as_view().as_contiguous_bytes().unwrap()[1], 255);
    assert_eq!(decoded.as_view().as_contiguous_bytes().unwrap()[2], 0);
}

// The decoded byte count must match the declared layout. Retain deep PPM
// samples as RGB16 and preserve the original PAM roundtrip regression.
#[cfg(feature = "pnm")]
#[test]
fn p3_ascii_ppm_16bit_retains_rgb16() {
    let data = b"P3\n1 1\n1000\n500 500 500\n";
    let decoded = decode(data, Unstoppable).unwrap();
    assert_eq!(decoded.format().layout(), zenpixels::SampleLayout::RGB16);
    assert_eq!(decoded.as_view().as_contiguous_bytes().unwrap().len(), 6);
    let expected: Vec<u8> = [32768_u16; 3]
        .into_iter()
        .flat_map(u16::to_ne_bytes)
        .collect();
    assert_eq!(decoded.as_view().as_contiguous_bytes().unwrap(), expected);

    // The exact fuzz invariant: PAM re-encode → re-decode is pixel-lossless.
    let pam = encode_pnm(
        decoded.as_view(),
        &zenbitmaps::PnmEncoderConfig::new().with_variant(zenbitmaps::PnmVariant::Pam),
        Unstoppable,
    )
    .unwrap();
    let decoded2 = decode(&pam, Unstoppable).unwrap();
    assert_eq!(
        decoded.as_view().as_contiguous_bytes().unwrap(),
        decoded2.as_view().as_contiguous_bytes().unwrap(),
        "PAM roundtrip must be lossless"
    );
    assert_eq!(decoded.width(), decoded2.width());
    assert_eq!(decoded.height(), decoded2.height());
}

// ASCII and binary deep PPM must return the same full-range U16 samples.
#[cfg(feature = "pnm")]
#[test]
fn p3_ascii_and_p6_binary_16bit_agree() {
    let ascii = b"P3\n2 1\n65535\n65535 0 32768 0 65535 32768\n";
    let a = decode(ascii, Unstoppable).unwrap();

    // Same image as binary P6 (big-endian 16-bit samples).
    let mut bin = Vec::from(&b"P6\n2 1\n65535\n"[..]);
    for s in [65535u16, 0, 32768, 0, 65535, 32768] {
        bin.extend_from_slice(&s.to_be_bytes());
    }
    let b = decode(&bin, Unstoppable).unwrap();

    assert_eq!(a.format().layout(), zenpixels::SampleLayout::RGB16);
    assert_eq!(b.format().layout(), zenpixels::SampleLayout::RGB16);
    assert_eq!(
        a.as_view().as_contiguous_bytes().unwrap(),
        b.as_view().as_contiguous_bytes().unwrap(),
        "ASCII and binary 16-bit PPM must decode to identical Rgb8 bytes"
    );
}

// ── Gray16 byte-order reconciliation (issue #12) ────────────────────
//
// `zenpixels::SampleLayout::GRAY16` is documented native-endian. Before #12 the binary
// P5/P7 decode path returned on-disk *big-endian* bytes verbatim while the
// ASCII P2 path emitted *native-endian* `u16`, so the same logical 16-bit
// image decoded to two different byte buffers on little-endian hosts — a
// consumer reinterpreting `pixels()` as `&[u16]` got byte-swapped values from
// binary inputs. Both paths now produce native-endian Gray16 (matching the
// doc-comment and farbfeld's BE→native convention), and `encode_pam` writes
// big-endian back out. Asymmetric, non-palindromic sample values so any
// byte-swap, sample transposition, or truncation is detectable.

#[cfg(feature = "pnm")]
const GRAY16_VALUES: [u16; 4] = [0x1234, 0xABCD, 0x00FF, 0xFF00];

#[cfg(feature = "pnm")]
fn gray16_p5_binary() -> Vec<u8> {
    let mut data = Vec::from(&b"P5\n2 2\n65535\n"[..]);
    for v in GRAY16_VALUES {
        data.extend_from_slice(&v.to_be_bytes()); // PGM 16-bit is big-endian on disk
    }
    data
}

#[cfg(feature = "pnm")]
fn gray16_p2_ascii() -> String {
    format!(
        "P2\n2 2\n65535\n{} {} {} {}\n",
        GRAY16_VALUES[0], GRAY16_VALUES[1], GRAY16_VALUES[2], GRAY16_VALUES[3]
    )
}

#[cfg(feature = "pnm")]
#[test]
fn p5_binary_gray16_decodes_native_endian() {
    let bin = gray16_p5_binary();
    let d = decode(&bin, Unstoppable).unwrap();
    assert_eq!(d.format().layout(), zenpixels::SampleLayout::GRAY16);
    assert_eq!(
        d.as_view().as_contiguous_bytes().unwrap().len(),
        8,
        "4 Gray16 samples = 8 bytes"
    );
    // Reinterpreting pixels() as native-endian u16 must yield the logical values.
    for (i, &expected) in GRAY16_VALUES.iter().enumerate() {
        let got = u16::from_ne_bytes([
            d.as_view().as_contiguous_bytes().unwrap()[i * 2],
            d.as_view().as_contiguous_bytes().unwrap()[i * 2 + 1],
        ]);
        assert_eq!(
            got, expected,
            "sample {i} must survive as native-endian u16"
        );
    }
}

#[cfg(feature = "pnm")]
#[test]
fn p5_binary_and_p2_ascii_gray16_agree() {
    let bin = gray16_p5_binary();
    let ascii = gray16_p2_ascii();
    let b = decode(&bin, Unstoppable).unwrap();
    let a = decode(ascii.as_bytes(), Unstoppable).unwrap();
    assert_eq!(b.format().layout(), zenpixels::SampleLayout::GRAY16);
    assert_eq!(a.format().layout(), zenpixels::SampleLayout::GRAY16);
    assert_eq!(
        a.as_view().as_contiguous_bytes().unwrap(),
        b.as_view().as_contiguous_bytes().unwrap(),
        "binary P5 and ASCII P2 16-bit grayscale must decode to identical Gray16 bytes (#12)"
    );
}

#[cfg(feature = "pnm")]
#[test]
fn p7_pam_binary_gray16_agrees_with_ascii() {
    // PAM (P7) binary Gray16, big-endian samples on disk.
    let mut pam_in = Vec::from(
        &b"P7\nWIDTH 2\nHEIGHT 2\nDEPTH 1\nMAXVAL 65535\nTUPLTYPE GRAYSCALE\nENDHDR\n"[..],
    );
    for v in GRAY16_VALUES {
        pam_in.extend_from_slice(&v.to_be_bytes());
    }
    let ascii = gray16_p2_ascii();
    let p = decode(&pam_in, Unstoppable).unwrap();
    let a = decode(ascii.as_bytes(), Unstoppable).unwrap();
    assert_eq!(p.format().layout(), zenpixels::SampleLayout::GRAY16);
    assert_eq!(
        p.as_view().as_contiguous_bytes().unwrap(),
        a.as_view().as_contiguous_bytes().unwrap(),
        "binary PAM and ASCII P2 16-bit grayscale must agree (#12)"
    );
}

#[cfg(feature = "pnm")]
#[test]
fn pam_roundtrip_gray16_lossless() {
    // The fuzz_roundtrip invariant: decode → encode_pam → decode is pixel-lossless
    // for Gray16. This only holds once decode (BE→native) and encode (native→BE)
    // agree; with the pre-#12 verbatim encode against a native-endian decode it
    // would byte-swap on every round.
    let bin = gray16_p5_binary();
    let d = decode(&bin, Unstoppable).unwrap();
    let pam = encode_pnm(
        d.as_view(),
        &PnmEncoderConfig::new().with_variant(zenbitmaps::PnmVariant::Pam),
        Unstoppable,
    )
    .unwrap();
    let d2 = decode(&pam, Unstoppable).unwrap();
    assert_eq!(d2.format().layout(), zenpixels::SampleLayout::GRAY16);
    assert_eq!(
        d.as_view().as_contiguous_bytes().unwrap(),
        d2.as_view().as_contiguous_bytes().unwrap(),
        "Gray16 PAM roundtrip must be lossless"
    );
    assert_eq!(d.width(), d2.width());
    assert_eq!(d.height(), d2.height());
}

#[cfg(feature = "pnm")]
#[test]
fn encode_pam_gray16_writes_big_endian_on_disk() {
    // A native-endian Gray16 buffer must serialize to big-endian on-disk bytes
    // (PAM spec) so files are portable and match the decode convention.
    let mut native = Vec::new();
    for v in GRAY16_VALUES {
        native.extend_from_slice(&v.to_ne_bytes());
    }
    let pam = crate::pixel_fixtures::encode_pam(
        &native,
        2,
        2,
        zenpixels::SampleLayout::GRAY16,
        Unstoppable,
    )
    .unwrap();

    // Body is the last 8 bytes (4 samples × 2 bytes); the header precedes it.
    let body = &pam[pam.len() - 8..];
    for (i, &expected) in GRAY16_VALUES.iter().enumerate() {
        let on_disk = u16::from_be_bytes([body[i * 2], body[i * 2 + 1]]);
        assert_eq!(
            on_disk, expected,
            "on-disk PAM 16-bit sample {i} must be big-endian"
        );
    }

    // And it re-decodes losslessly back to the native-endian buffer.
    let decoded = decode(&pam, Unstoppable).unwrap();
    assert_eq!(
        decoded.as_view().as_contiguous_bytes().unwrap(),
        &native[..]
    );
}

#[cfg(feature = "pnm")]
#[test]
fn gray16_nonmax_maxval_binary_ascii_agree() {
    // Sub-65535 MAXVAL normalizes to the full U16 range in both paths.
    let vals: [u16; 4] = [0, 100, 2048, 4095];
    let mut bin = Vec::from(&b"P5\n2 2\n4095\n"[..]);
    for v in vals {
        bin.extend_from_slice(&v.to_be_bytes());
    }
    let ascii = format!(
        "P2\n2 2\n4095\n{} {} {} {}\n",
        vals[0], vals[1], vals[2], vals[3]
    );

    let b = decode(&bin, Unstoppable).unwrap();
    let a = decode(ascii.as_bytes(), Unstoppable).unwrap();
    assert_eq!(b.format().layout(), zenpixels::SampleLayout::GRAY16);
    assert_eq!(a.format().layout(), zenpixels::SampleLayout::GRAY16);
    assert_eq!(
        a.as_view().as_contiguous_bytes().unwrap(),
        b.as_view().as_contiguous_bytes().unwrap(),
        "binary and ASCII Gray16 must agree at a non-max maxval"
    );
    for (i, &raw) in vals.iter().enumerate() {
        let expected = ((u32::from(raw) * 65535 + 2047) / 4095) as u16;
        let got = u16::from_ne_bytes([
            b.as_view().as_contiguous_bytes().unwrap()[i * 2],
            b.as_view().as_contiguous_bytes().unwrap()[i * 2 + 1],
        ]);
        assert_eq!(
            got, expected,
            "Gray16 sample {i} must normalize to full range"
        );
    }
}

#[cfg(feature = "pnm")]
#[test]
fn gray16_tall_crosses_stop_interval_and_roundtrips() {
    // 2×40 = 80 samples; the decode stop-interval is w·depth·16 = 32 samples, so
    // the new byte-swap loop runs the periodic stop.check() at i=0,32,64 — more
    // than one row group. Distinct per-sample values catch any transposition or
    // partial-loop bug, and the PAM roundtrip exercises the encode loop the same way.
    let (w, h) = (2u32, 40u32);
    let vals: Vec<u16> = (0..(w * h))
        .map(|i| (i as u16).wrapping_mul(1657))
        .collect();
    let mut bin = format!("P5\n{w} {h}\n65535\n").into_bytes();
    for &v in &vals {
        bin.extend_from_slice(&v.to_be_bytes());
    }

    let d = decode(&bin, Unstoppable).unwrap();
    assert_eq!(d.format().layout(), zenpixels::SampleLayout::GRAY16);
    assert_eq!(
        d.as_view().as_contiguous_bytes().unwrap().len(),
        (w * h) as usize * 2
    );
    for (i, &expected) in vals.iter().enumerate() {
        let got = u16::from_ne_bytes([
            d.as_view().as_contiguous_bytes().unwrap()[i * 2],
            d.as_view().as_contiguous_bytes().unwrap()[i * 2 + 1],
        ]);
        assert_eq!(
            got, expected,
            "tall Gray16 sample {i} must survive native-endian"
        );
    }

    // decode → encode_pam → decode is lossless across the multi-interval image.
    let pam = encode_pnm(
        d.as_view(),
        &PnmEncoderConfig::new().with_variant(zenbitmaps::PnmVariant::Pam),
        Unstoppable,
    )
    .unwrap();
    let d2 = decode(&pam, Unstoppable).unwrap();
    assert_eq!(
        d.as_view().as_contiguous_bytes().unwrap(),
        d2.as_view().as_contiguous_bytes().unwrap(),
        "tall Gray16 PAM roundtrip must be lossless"
    );
    assert_eq!((d2.width(), d2.height()), (w, h));
}

// A `Stop` that returns Ok for the first `n` calls, then Cancelled. Used to trip
// the *periodic* check inside the Gray16 byte-swap loops (a plain always-stop
// fires at the top-level guard before the loop is reached). `AtomicUsize`
// because `enough::Stop` requires `Sync`.
#[cfg(feature = "pnm")]
struct StopAfter(core::sync::atomic::AtomicUsize);
#[cfg(feature = "pnm")]
impl StopAfter {
    fn new(n: usize) -> Self {
        Self(core::sync::atomic::AtomicUsize::new(n))
    }
}
#[cfg(feature = "pnm")]
impl enough::Stop for StopAfter {
    fn check(&self) -> core::result::Result<(), enough::StopReason> {
        use core::sync::atomic::Ordering;
        // Decrement-if-nonzero; once the budget hits zero, report Cancelled.
        loop {
            let r = self.0.load(Ordering::Relaxed);
            if r == 0 {
                return Err(enough::StopReason::Cancelled);
            }
            if self
                .0
                .compare_exchange_weak(r, r - 1, Ordering::Relaxed, Ordering::Relaxed)
                .is_ok()
            {
                return Ok(());
            }
        }
    }
}

#[cfg(feature = "pnm")]
fn gray16_tall_p5(w: u32, h: u32) -> Vec<u8> {
    let mut bin = format!("P5\n{w} {h}\n65535\n").into_bytes();
    for i in 0..(w * h) {
        bin.extend_from_slice(&(i as u16).to_be_bytes());
    }
    bin
}

#[cfg(feature = "pnm")]
#[test]
fn gray16_decode_cancellation_in_loop() {
    // 2×40 → loop checks at i=0,32,64. remaining=2 passes the top-level guard
    // and i=0, then trips inside the loop → Cancelled (and never completes).
    let bin = gray16_tall_p5(2, 40);
    let stop = StopAfter::new(2);
    let result = decode(&bin, &stop);
    assert!(
        matches!(
            result.as_ref().map_err(|e| e.error()),
            Err(BitmapError::Cancelled(_))
        ),
        "Gray16 binary decode must honor cancellation in its byte-swap loop"
    );
}

#[cfg(feature = "pnm")]
#[test]
fn encode_pam_gray16_cancellation_in_loop() {
    // Same shape on the encode side: the new Gray16 arm's periodic check must
    // propagate cancellation. Native-endian input buffer of 80 samples.
    let mut native = Vec::new();
    for i in 0..80u16 {
        native.extend_from_slice(&i.to_ne_bytes());
    }
    let result = crate::pixel_fixtures::encode_pam(
        &native,
        2,
        40,
        zenpixels::SampleLayout::GRAY16,
        StopAfter::new(2),
    );
    assert!(
        matches!(
            result
                .as_ref()
                .err()
                .and_then(crate::pixel_fixtures::bitmap_error),
            Some(BitmapError::Cancelled(_))
        ),
        "encode_pam Gray16 must honor cancellation in its byte-swap loop"
    );
}

#[cfg(feature = "pnm")]
#[test]
fn gray16_ascii_source_pam_roundtrip_lossless() {
    // Complements pam_roundtrip_gray16_lossless: an ASCII-sourced Gray16 buffer
    // must also survive decode → encode_pam → decode unchanged.
    let ascii = gray16_p2_ascii();
    let d = decode(ascii.as_bytes(), Unstoppable).unwrap();
    assert_eq!(d.format().layout(), zenpixels::SampleLayout::GRAY16);
    let pam = encode_pnm(
        d.as_view(),
        &PnmEncoderConfig::new().with_variant(zenbitmaps::PnmVariant::Pam),
        Unstoppable,
    )
    .unwrap();
    let d2 = decode(&pam, Unstoppable).unwrap();
    assert_eq!(
        d.as_view().as_contiguous_bytes().unwrap(),
        d2.as_view().as_contiguous_bytes().unwrap(),
        "ASCII-sourced Gray16 PAM roundtrip must be lossless"
    );
}

#[cfg(feature = "pnm")]
#[test]
fn gray16_edge_dimensions() {
    // 1×1 (single sample) and 3×1 (odd width) — guards off-by-one / transposition
    // in the chunked byte-swap loop. Binary and ASCII must agree for both.
    // 1×1
    let one_bin = {
        let mut v = Vec::from(&b"P5\n1 1\n65535\n"[..]);
        v.extend_from_slice(&0xBEEFu16.to_be_bytes());
        v
    };
    let d = decode(&one_bin, Unstoppable).unwrap();
    assert_eq!(d.as_view().as_contiguous_bytes().unwrap().len(), 2);
    assert_eq!(
        u16::from_ne_bytes([
            d.as_view().as_contiguous_bytes().unwrap()[0],
            d.as_view().as_contiguous_bytes().unwrap()[1]
        ]),
        0xBEEF
    );

    // 3×1 odd width, binary vs ASCII
    let three = [0x0102u16, 0x0304, 0x0506];
    let mut three_bin = Vec::from(&b"P5\n3 1\n65535\n"[..]);
    for v in three {
        three_bin.extend_from_slice(&v.to_be_bytes());
    }
    let three_ascii = format!("P2\n3 1\n65535\n{} {} {}\n", three[0], three[1], three[2]);
    let tb = decode(&three_bin, Unstoppable).unwrap();
    let ta = decode(three_ascii.as_bytes(), Unstoppable).unwrap();
    assert_eq!(
        tb.as_view().as_contiguous_bytes().unwrap(),
        ta.as_view().as_contiguous_bytes().unwrap(),
        "3×1 Gray16 binary/ASCII must agree"
    );
    assert_eq!(tb.as_view().as_contiguous_bytes().unwrap().len(), 6);
}

#[cfg(feature = "pnm")]
#[test]
fn gray16_binary_truncated_errors() {
    // P5 declares 2×2 (8 bytes of 16-bit samples) but supplies only 6 — must be
    // a clean Err (UnexpectedEof), not a panic or a short buffer.
    let mut data = Vec::from(&b"P5\n2 2\n65535\n"[..]);
    data.extend_from_slice(&[0x00, 0x10, 0x00, 0x20, 0x00]); // 5 bytes, need 8
    let result = decode(&data, Unstoppable);
    assert!(
        matches!(
            result.as_ref().map_err(|e| e.error()),
            Err(BitmapError::UnexpectedEof)
        ),
        "truncated binary Gray16 must return UnexpectedEof, got {result:?}"
    );
}

// ── PNM encode layout coverage ──────────────────────────────────────
//
// crate::pixel_fixtures::encode_pgm(color → luma) and crate::pixel_fixtures::encode_ppm(swizzle / drop-alpha / replicate)
// accept several input layouts that previously had no test coverage. Luma uses
// the integer Rec.601 weights `(r·299 + g·587 + b·114 + 500) / 1000`:
// pure red → 76, green → 150, blue → 29, white → 255.

#[cfg(feature = "pnm")]
fn assert_pgm_luma(
    pixels: &[u8],
    w: u32,
    h: u32,
    layout: zenpixels::SampleLayout,
    expected: &[u8],
) {
    let pgm = crate::pixel_fixtures::encode_pgm(pixels, w, h, layout, Unstoppable).unwrap();
    let d = decode(&pgm, Unstoppable).unwrap();
    assert_eq!(d.format().layout(), zenpixels::SampleLayout::GRAY8);
    assert_eq!(
        d.as_view().as_contiguous_bytes().unwrap(),
        expected,
        "PGM luma mismatch for {layout:?}"
    );
}

#[cfg(feature = "pnm")]
fn assert_ppm_rgb(
    pixels: &[u8],
    w: u32,
    h: u32,
    layout: zenpixels::SampleLayout,
    expected_rgb: &[u8],
) {
    let ppm = crate::pixel_fixtures::encode_ppm(pixels, w, h, layout, Unstoppable).unwrap();
    let d = decode(&ppm, Unstoppable).unwrap();
    assert_eq!(d.format().layout(), zenpixels::SampleLayout::RGB8);
    assert_eq!(
        d.as_view().as_contiguous_bytes().unwrap(),
        expected_rgb,
        "PPM output mismatch for {layout:?}"
    );
}

#[cfg(feature = "pnm")]
#[test]
fn encode_pgm_luma_from_color_layouts() {
    let expected = [76u8, 150, 29, 255]; // red, green, blue, white
    // Rgb8
    assert_pgm_luma(
        &[255, 0, 0, 0, 255, 0, 0, 0, 255, 255, 255, 255],
        4,
        1,
        zenpixels::SampleLayout::RGB8,
        &expected,
    );
    // Bgr8: same pixels in B,G,R order → identical luma.
    assert_pgm_luma(
        &[0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255],
        4,
        1,
        zenpixels::SampleLayout::BGR8,
        &expected,
    );
    // Rgba8: alpha is ignored by luma.
    assert_pgm_luma(
        &[
            255, 0, 0, 10, 0, 255, 0, 20, 0, 0, 255, 30, 255, 255, 255, 40,
        ],
        4,
        1,
        zenpixels::SampleLayout::RGBA8,
        &expected,
    );
    // Bgra8 and Bgrx8 share the encoder arm.
    assert_pgm_luma(
        &[
            0, 0, 255, 10, 0, 255, 0, 20, 255, 0, 0, 30, 255, 255, 255, 40,
        ],
        4,
        1,
        zenpixels::SampleLayout::BGRA8,
        &expected,
    );
    assert_pgm_luma(
        &[0, 0, 255, 0, 0, 255, 0, 0, 255, 0, 0, 0, 255, 255, 255, 0],
        4,
        1,
        zenpixels::SampleLayout::BGRX8,
        &expected,
    );
}

#[cfg(feature = "pnm")]
#[test]
fn encode_ppm_from_non_rgb_layouts() {
    // Bgr8 → swizzle to RGB.
    assert_ppm_rgb(
        &[10, 20, 30],
        1,
        1,
        zenpixels::SampleLayout::BGR8,
        &[30, 20, 10],
    );
    // Rgba8 → drop alpha.
    assert_ppm_rgb(
        &[255, 0, 0, 128],
        1,
        1,
        zenpixels::SampleLayout::RGBA8,
        &[255, 0, 0],
    );
    // Bgra8 → swizzle + drop alpha.
    assert_ppm_rgb(
        &[100, 150, 200, 255],
        1,
        1,
        zenpixels::SampleLayout::BGRA8,
        &[200, 150, 100],
    );
    // Bgrx8 → swizzle, ignore padding byte.
    assert_ppm_rgb(
        &[100, 150, 200, 0],
        1,
        1,
        zenpixels::SampleLayout::BGRX8,
        &[200, 150, 100],
    );
    // Gray8 → replicate to 3 channels.
    assert_ppm_rgb(
        &[128],
        1,
        1,
        zenpixels::SampleLayout::GRAY8,
        &[128, 128, 128],
    );
}

#[cfg(feature = "pnm")]
#[test]
fn pfm_roundtrip_grayf32_and_rgbf32() {
    // encode_pfm writes a -1.0 (little-endian, unit) scale and bottom-to-top
    // rows; decode reads the LE branch and normalizes back to top-down, so a
    // roundtrip of exactly-representable values is byte-lossless. Exercises the
    // PFM encode loop and decode's little-endian path together.
    let gray: Vec<u8> = [1.0f32, 2.0, 3.0, 4.0]
        .iter()
        .flat_map(|f| f.to_ne_bytes())
        .collect();
    let pfm_g = crate::pixel_fixtures::encode_pfm(
        &gray,
        2,
        2,
        zenpixels::SampleLayout::GRAYF32,
        Unstoppable,
    )
    .unwrap();
    let dg = decode(&pfm_g, Unstoppable).unwrap();
    assert_eq!(dg.format().layout(), zenpixels::SampleLayout::GRAYF32);
    assert_eq!(
        dg.as_view().as_contiguous_bytes().unwrap(),
        &gray[..],
        "GrayF32 PFM roundtrip must be lossless"
    );

    let rgb: Vec<u8> = [0.25f32, 0.5, 0.75, 1.0, 0.0, 0.125]
        .iter()
        .flat_map(|f| f.to_ne_bytes())
        .collect();
    let pfm_r =
        crate::pixel_fixtures::encode_pfm(&rgb, 2, 1, zenpixels::SampleLayout::RGBF32, Unstoppable)
            .unwrap();
    let dr = decode(&pfm_r, Unstoppable).unwrap();
    assert_eq!(dr.format().layout(), zenpixels::SampleLayout::RGBF32);
    assert_eq!(
        dr.as_view().as_contiguous_bytes().unwrap(),
        &rgb[..],
        "RgbF32 PFM roundtrip must be lossless"
    );
}

#[cfg(feature = "pnm")]
#[test]
fn encode_pnm_unsupported_layouts_error() {
    // encode_pgm can't reduce a float layout to luma.
    assert!(matches!(
        crate::pixel_fixtures::encode_pgm(
            bytemuck::bytes_of(&0f32),
            1,
            1,
            zenpixels::SampleLayout::GRAYF32,
            Unstoppable
        )
        .as_ref()
        .err()
        .and_then(crate::pixel_fixtures::bitmap_error),
        Some(BitmapError::UnsupportedOperation(
            zencodec::UnsupportedOperation::PixelFormat
        ))
    ));
    // PPM requires RGB samples at this depth.
    assert!(matches!(
        crate::pixel_fixtures::encode_ppm(
            bytemuck::bytes_of(&0u16),
            1,
            1,
            zenpixels::SampleLayout::GRAY16,
            Unstoppable
        )
        .as_ref()
        .err()
        .and_then(crate::pixel_fixtures::bitmap_error),
        Some(BitmapError::UnsupportedOperation(
            zencodec::UnsupportedOperation::PixelFormat
        ))
    ));
    // encode_pam rejects float layouts.
    assert!(matches!(
        crate::pixel_fixtures::encode_pam(
            bytemuck::bytes_of(&0f32),
            1,
            1,
            zenpixels::SampleLayout::GRAYF32,
            Unstoppable
        )
        .as_ref()
        .err()
        .and_then(crate::pixel_fixtures::bitmap_error),
        Some(BitmapError::UnsupportedOperation(
            zencodec::UnsupportedOperation::PixelFormat
        ))
    ));
    // encode_pfm requires a float layout.
    assert!(matches!(
        crate::pixel_fixtures::encode_pfm(
            &[0u8; 1],
            1,
            1,
            zenpixels::SampleLayout::GRAY8,
            Unstoppable
        )
        .as_ref()
        .err()
        .and_then(crate::pixel_fixtures::bitmap_error),
        Some(BitmapError::UnsupportedOperation(
            zencodec::UnsupportedOperation::PixelFormat
        ))
    ));
}

#[cfg(feature = "pnm")]
#[test]
fn encode_pnm_buffer_too_small_errors() {
    // Claims 2×2 RGB (12 bytes) but supplies 6.
    assert!(matches!(
        crate::pixel_fixtures::encode_ppm(
            &[0u8; 6],
            2,
            2,
            zenpixels::SampleLayout::RGB8,
            Unstoppable
        )
        .as_ref()
        .err()
        .and_then(crate::pixel_fixtures::bitmap_error),
        Some(BitmapError::BufferTooSmall { .. })
    ));
    // Claims 2×2 Gray8 (4 bytes) but supplies 1.
    assert!(matches!(
        crate::pixel_fixtures::encode_pgm(
            &[0u8; 1],
            2,
            2,
            zenpixels::SampleLayout::GRAY8,
            Unstoppable
        )
        .as_ref()
        .err()
        .and_then(crate::pixel_fixtures::bitmap_error),
        Some(BitmapError::BufferTooSmall { .. })
    ));
}

#[cfg(feature = "pnm")]
#[test]
fn encode_color_arms_honor_in_loop_cancellation() {
    // The per-pixel swizzle loops in encode_ppm/encode_pam must propagate
    // cancellation. There are two pre-loop guards (the public wrapper and the
    // internal encode_pnm entry), so StopAfter(2) passes both, then trips at the
    // loop's first periodic check — exercising the map_err error closures each
    // color arm shares. A tall 1×20 image guarantees the loop is entered.
    let h = 20u32;
    let rgba = vec![0u8; (h * 4) as usize];
    let bgr = vec![0u8; (h * 3) as usize];
    let attempts = [
        crate::pixel_fixtures::encode_ppm(
            &rgba,
            1,
            h,
            zenpixels::SampleLayout::RGBA8,
            StopAfter::new(2),
        ),
        crate::pixel_fixtures::encode_pam(
            &bgr,
            1,
            h,
            zenpixels::SampleLayout::BGR8,
            StopAfter::new(2),
        ),
        crate::pixel_fixtures::encode_pam(
            &rgba,
            1,
            h,
            zenpixels::SampleLayout::BGRA8,
            StopAfter::new(2),
        ),
        crate::pixel_fixtures::encode_pam(
            &rgba,
            1,
            h,
            zenpixels::SampleLayout::BGRX8,
            StopAfter::new(2),
        ),
    ];
    for r in &attempts {
        assert!(
            matches!(
                r.as_ref()
                    .err()
                    .and_then(crate::pixel_fixtures::bitmap_error),
                Some(BitmapError::Cancelled(_))
            ),
            "encode color arm must honor in-loop cancellation"
        );
    }
}

// ── PNM decode error-path coverage ──────────────────────────────────
//
// Reachable validation/edge paths in the decoder that had no coverage: PAM
// header validation and the PFM big-endian branch + truncation.

#[cfg(feature = "pnm")]
#[test]
fn pam_header_validation_errors() {
    let cases: &[(&[u8], &str)] = &[
        (
            b"P7\nWIDTH 0\nHEIGHT 1\nDEPTH 1\nMAXVAL 255\nTUPLTYPE GRAYSCALE\nENDHDR\n",
            "zero width",
        ),
        (
            b"P7\nWIDTH 1\nHEIGHT 0\nDEPTH 1\nMAXVAL 255\nTUPLTYPE GRAYSCALE\nENDHDR\n",
            "zero height",
        ),
        (
            b"P7\nWIDTH 1\nHEIGHT 1\nDEPTH 0\nMAXVAL 255\nTUPLTYPE X\nENDHDR\n",
            "zero depth",
        ),
        (
            b"P7\nWIDTH 1\nHEIGHT 1\nDEPTH 5\nMAXVAL 255\nTUPLTYPE X\nENDHDR\n",
            "unsupported depth 5",
        ),
        (b"P7\nWIDTH 1\nHEIGHT 1\nDEPTH 1\nMAXVAL 255\n", "no ENDHDR"),
    ];
    for (data, what) in cases {
        assert!(
            decode(data, Unstoppable).is_err(),
            "PAM with {what} must be rejected"
        );
    }
}

#[cfg(feature = "pnm")]
#[test]
fn pfm_big_endian_scale_applies_magnitude() {
    // Positive scale ⇒ big-endian file (decode's BE branch). The scale magnitude
    // multiplies every sample: 2.0 · [1,2,3] = [2,4,6]. 1×1 RGB so row order is moot.
    let mut data = Vec::from(&b"PF\n1 1\n2.0\n"[..]);
    for f in [1.0f32, 2.0, 3.0] {
        data.extend_from_slice(&f.to_be_bytes());
    }
    let d = decode(&data, Unstoppable).unwrap();
    assert_eq!(d.format().layout(), zenpixels::SampleLayout::RGBF32);
    let px = d.as_view().as_contiguous_bytes().unwrap();
    let got: Vec<f32> = px
        .as_chunks::<4>()
        .0
        .iter()
        .map(|c| f32::from_ne_bytes([c[0], c[1], c[2], c[3]]))
        .collect();
    assert_eq!(
        got,
        vec![2.0, 4.0, 6.0],
        "BE PFM must apply scale magnitude"
    );
}

#[cfg(feature = "pnm")]
#[test]
fn pfm_odd_rows_decode_exactly_in_both_byte_orders() {
    let upper = [
        0.0_f32,
        -0.0,
        -1.0,
        3.5,
        9.0,
        -11.5,
        f32::MIN_POSITIVE,
        4.0,
        0.5,
    ];
    let lower = [0.0_f32, 2.0, 1.0, -3.5, 0.25, -5.0, 1.25, f32::MAX, -0.5];
    let expected: Vec<u8> = upper
        .into_iter()
        .chain(lower)
        .flat_map(|sample| (sample * 0.75).to_ne_bytes())
        .collect();
    for (scale, file_bytes) in [
        ("-0.75", f32::to_le_bytes as fn(f32) -> [u8; 4]),
        ("0.75", f32::to_be_bytes),
    ] {
        let mut input = format!("Pf\n9 2\n{scale}\n").into_bytes();
        input.extend(lower.into_iter().chain(upper).flat_map(file_bytes));
        input.extend(b"trailing");
        let decoded = decode(&input, Unstoppable).unwrap();
        assert_eq!(decoded.as_view().as_contiguous_bytes().unwrap(), expected);
    }
}

#[cfg(feature = "pnm")]
#[test]
fn pfm_truncated_pixel_data_errors() {
    // Declares 2×2 grayscale (4 floats = 16 bytes) but supplies 4 — must error,
    // not panic or read past the buffer.
    let mut data = Vec::from(&b"Pf\n2 2\n-1.0\n"[..]);
    data.extend_from_slice(&1.0f32.to_ne_bytes()); // 4 of 16 bytes
    assert!(
        matches!(
            decode(&data, Unstoppable).as_ref().map_err(|e| e.error()),
            Err(BitmapError::UnexpectedEof)
        ),
        "truncated PFM must return UnexpectedEof"
    );
}

#[cfg(feature = "pnm")]
#[test]
fn pam_16bit_rgb_and_rgba_retain_u16() {
    // Deep PAM preserves every channel, including alpha, as native U16.
    let mut rgb =
        Vec::from(&b"P7\nWIDTH 1\nHEIGHT 1\nDEPTH 3\nMAXVAL 65535\nTUPLTYPE RGB\nENDHDR\n"[..]);
    for v in [65535u16, 0, 32768] {
        rgb.extend_from_slice(&v.to_be_bytes());
    }
    let d = decode(&rgb, Unstoppable).unwrap();
    assert_eq!(d.format().layout(), zenpixels::SampleLayout::RGB16);
    assert_eq!(
        d.as_view().as_contiguous_bytes().unwrap(),
        [65535_u16, 0, 32768]
            .into_iter()
            .flat_map(u16::to_ne_bytes)
            .collect::<Vec<_>>()
    );

    let mut rgba = Vec::from(
        &b"P7\nWIDTH 1\nHEIGHT 1\nDEPTH 4\nMAXVAL 65535\nTUPLTYPE RGB_ALPHA\nENDHDR\n"[..],
    );
    for v in [65535u16, 0, 32768, 65535] {
        rgba.extend_from_slice(&v.to_be_bytes());
    }
    let d = decode(&rgba, Unstoppable).unwrap();
    assert_eq!(d.format().layout(), zenpixels::SampleLayout::RGBA16);
    assert_eq!(
        d.as_view().as_contiguous_bytes().unwrap(),
        [65535_u16, 0, 32768, 65535]
            .into_iter()
            .flat_map(u16::to_ne_bytes)
            .collect::<Vec<_>>()
    );
    let encoded = encode_pnm(
        d.as_view(),
        &PnmEncoderConfig::new().with_variant(zenbitmaps::PnmVariant::Pam),
        Unstoppable,
    )
    .unwrap();
    assert_eq!(
        decode(&encoded, Unstoppable)
            .unwrap()
            .as_view()
            .as_contiguous_bytes()
            .unwrap(),
        d.as_view().as_contiguous_bytes().unwrap()
    );
}

// ── P4 (binary PBM) ────────────────────────────────────────────────

#[cfg(feature = "pnm")]
#[test]
fn p4_binary_pbm_8x1() {
    // 8 pixels in one byte: 0b10101010 = pixels: B,W,B,W,B,W,B,W
    let mut data = Vec::from(&b"P4\n8 1\n"[..]);
    data.push(0b10101010);
    let decoded = decode(&data, Unstoppable).unwrap();
    assert_eq!(decoded.width(), 8);
    assert_eq!(decoded.height(), 1);
    assert_eq!(
        decoded.as_view().as_contiguous_bytes().unwrap(),
        &[0, 255, 0, 255, 0, 255, 0, 255]
    );
}

#[cfg(feature = "pnm")]
#[test]
fn p4_binary_pbm_3x1_padded() {
    // 3 pixels = 3 bits used, 5 bits padding in byte
    // 0b11100000 = pixels: B,B,B (+ 5 padding bits)
    let mut data = Vec::from(&b"P4\n3 1\n"[..]);
    data.push(0b11100000);
    let decoded = decode(&data, Unstoppable).unwrap();
    assert_eq!(decoded.width(), 3);
    assert_eq!(decoded.as_view().as_contiguous_bytes().unwrap(), &[0, 0, 0]);
}

#[cfg(feature = "pnm")]
#[test]
fn p4_binary_pbm_2x2() {
    // Row 1: 0b10000000 → B,W (6 padding bits)
    // Row 2: 0b01000000 → W,B (6 padding bits)
    let mut data = Vec::from(&b"P4\n2 2\n"[..]);
    data.push(0b10000000);
    data.push(0b01000000);
    let decoded = decode(&data, Unstoppable).unwrap();
    assert_eq!(
        decoded.as_view().as_contiguous_bytes().unwrap(),
        &[0, 255, 255, 0]
    );
}

#[cfg(feature = "pnm")]
#[test]
fn p4_binary_pbm_16x1() {
    // 16 pixels = 2 bytes, all white (0x00, 0x00)
    let mut data = Vec::from(&b"P4\n16 1\n"[..]);
    data.push(0x00);
    data.push(0x00);
    let decoded = decode(&data, Unstoppable).unwrap();
    assert_eq!(decoded.width(), 16);
    assert!(
        decoded
            .as_view()
            .as_contiguous_bytes()
            .unwrap()
            .iter()
            .all(|&p| p == 255)
    );
}

#[cfg(feature = "pnm")]
#[test]
fn p4_binary_pbm_all_black() {
    let mut data = Vec::from(&b"P4\n8 1\n"[..]);
    data.push(0xFF);
    let decoded = decode(&data, Unstoppable).unwrap();
    assert!(
        decoded
            .as_view()
            .as_contiguous_bytes()
            .unwrap()
            .iter()
            .all(|&p| p == 0)
    );
}

// ── Format detection ────────────────────────────────────────────────

// ── P1-P4 error cases ───────────────────────────────────────────────

#[cfg(feature = "pnm")]
#[test]
fn p1_truncated() {
    assert!(decode(b"P1\n2 2\n1 0\n", Unstoppable).is_err()); // only 2 of 4 pixels
}

#[cfg(feature = "pnm")]
#[test]
fn p1_invalid_char() {
    assert!(decode(b"P1\n1 1\n2\n", Unstoppable).is_err()); // '2' invalid for PBM
}

#[cfg(feature = "pnm")]
#[test]
fn p2_truncated() {
    assert!(decode(b"P2\n2 1\n255\n42\n", Unstoppable).is_err()); // 1 of 2 samples
}

#[cfg(feature = "pnm")]
#[test]
fn p3_truncated() {
    assert!(decode(b"P3\n1 1\n255\n10 20\n", Unstoppable).is_err()); // 2 of 3 channels
}

#[cfg(feature = "pnm")]
#[test]
fn p4_truncated() {
    assert!(decode(b"P4\n16 1\n\x00", Unstoppable).is_err()); // need 2 bytes, got 1
}

#[cfg(feature = "pnm")]
#[test]
fn p2_zero_dimensions() {
    assert!(decode(b"P2\n0 1\n255\n", Unstoppable).is_err());
}

#[test]
fn detect_format_p1_p4() {
    assert_eq!(detect_format(b"P1\n1 1\n0"), Some(ImageFormat::Pnm));
    assert_eq!(detect_format(b"P2\n1 1\n255\n0"), Some(ImageFormat::Pnm));
    assert_eq!(
        detect_format(b"P3\n1 1\n255\n0 0 0"),
        Some(ImageFormat::Pnm)
    );
    assert_eq!(detect_format(b"P4\n1 1\n\x00"), Some(ImageFormat::Pnm));
}

#[cfg(feature = "pnm")]
#[test]
fn pam_roundtrip_rgba8() {
    let pixels = vec![
        255, 0, 0, 255, 0, 255, 0, 128, 0, 0, 255, 0, 128, 128, 128, 255,
    ];
    let encoded = crate::pixel_fixtures::encode_pam(
        &pixels,
        2,
        2,
        zenpixels::SampleLayout::RGBA8,
        Unstoppable,
    )
    .unwrap();
    let decoded = decode(&encoded, Unstoppable).unwrap();
    assert_eq!(decoded.format().layout(), zenpixels::SampleLayout::RGBA8);
    assert_eq!(
        decoded.as_view().as_contiguous_bytes().unwrap(),
        &pixels[..]
    );
    assert!(decoded.is_borrowed());
}

#[cfg(feature = "pnm")]
#[test]
fn pgm_roundtrip_gray8() {
    let pixels = vec![0, 64, 128, 192, 255, 100];
    let encoded = crate::pixel_fixtures::encode_pgm(
        &pixels,
        3,
        2,
        zenpixels::SampleLayout::GRAY8,
        Unstoppable,
    )
    .unwrap();
    let decoded = decode(&encoded, Unstoppable).unwrap();
    assert_eq!(decoded.format().layout(), zenpixels::SampleLayout::GRAY8);
    assert_eq!(
        decoded.as_view().as_contiguous_bytes().unwrap(),
        &pixels[..]
    );
    assert!(decoded.is_borrowed());
}

#[cfg(feature = "bmp")]
#[test]
fn bmp_roundtrip_rgb8() {
    let pixels = vec![
        255, 0, 0, 0, 255, 0, 0, 0, 255, 128, 128, 128, 64, 64, 64, 0, 0, 0,
    ];
    let encoded = crate::pixel_fixtures::encode_bmp(
        &pixels,
        3,
        2,
        zenpixels::SampleLayout::RGB8,
        Unstoppable,
    )
    .unwrap();
    assert_eq!(&encoded[0..2], b"BM");

    let decoded = decode_bmp(&encoded, &BmpDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!(decoded.width(), 3);
    assert_eq!(decoded.height(), 2);
    assert_eq!(decoded.format().layout(), zenpixels::SampleLayout::RGB8);
    assert_eq!(
        decoded.as_view().as_contiguous_bytes().unwrap(),
        &pixels[..]
    );
    let _owned: zenpixels::PixelBuf = decoded;

    // Auto-detect now recognizes BMP via "BM" magic
    let auto_decoded = decode(&encoded, Unstoppable).unwrap();
    assert_eq!(
        auto_decoded.as_view().as_contiguous_bytes().unwrap(),
        &pixels[..]
    );
}

#[cfg(feature = "bmp")]
#[test]
fn bmp_roundtrip_rgba8() {
    let pixels = vec![
        255, 0, 0, 255, 0, 255, 0, 128, 0, 0, 255, 64, 128, 128, 128, 255,
    ];
    let encoded = crate::pixel_fixtures::encode_bmp(
        &pixels,
        2,
        2,
        zenpixels::SampleLayout::RGBA8,
        Unstoppable,
    )
    .unwrap();
    let decoded = decode_bmp(&encoded, &BmpDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!(decoded.format().layout(), zenpixels::SampleLayout::RGBA8);
    assert_eq!(
        decoded.as_view().as_contiguous_bytes().unwrap(),
        &pixels[..]
    );
}

#[cfg(feature = "bmp")]
#[test]
fn bmp32_top_down_and_partial_pixel() {
    let pixels: Vec<u8> = (1..=24).collect();
    let mut bmp = crate::pixel_fixtures::encode_bmp(
        &pixels,
        2,
        3,
        zenpixels::SampleLayout::RGBA8,
        Unstoppable,
    )
    .unwrap();
    let offset = u32::from_le_bytes(bmp[10..14].try_into().unwrap()) as usize;
    let bottom_up = bmp.split_off(offset);
    bmp[22..26].copy_from_slice(&(-3i32).to_le_bytes());
    for row in bottom_up.rchunks_exact(8) {
        bmp.extend_from_slice(row);
    }
    assert_eq!(
        decode_bmp(&bmp, &BmpDecoderConfig::new(), Unstoppable)
            .unwrap()
            .as_view()
            .as_contiguous_bytes()
            .unwrap(),
        pixels
    );
    let native = bmp::decode_native(&bmp, None, Unstoppable).unwrap();
    assert!(
        native
            .as_view()
            .as_contiguous_bytes()
            .unwrap()
            .as_chunks::<4>()
            .0
            .iter()
            .zip(pixels.as_chunks::<4>().0)
            .all(|(&bgra, &[r, g, b, a])| bgra == [b, g, r, a])
    );

    // Partial-pixel recovery for BI_RGB reads each component independently.
    bmp[30..34].copy_from_slice(&0u32.to_le_bytes());
    bmp.pop();
    let mut expected = pixels;
    expected[23] = 0;
    let decoded = decode_bmp(
        &bmp,
        &BmpDecoderConfig::new().with_permissiveness(BmpPermissiveness::Permissive),
        Unstoppable,
    )
    .unwrap();
    assert_eq!(decoded.as_view().as_contiguous_bytes().unwrap(), expected);
}

// ── 8bpp Gray8 roundtrip regression ─────────────────────────────────
//
// Regression for a decode bug where the 8-bit-grayscale scanline reader
// shared the 24-bit RGB code path and incorrectly applied the BGR<->RGB
// channel swap (`chunks_exact_mut(3).swap(0, 2)`) to single-channel Gray8
// rows, scrambling pixels in 3-byte groups (and dropping the trailing
// remainder for odd widths). The encoders were always correct; decode did
// not invert a well-formed bottom-up 8bpp encode. See the BMP entry in
// CHANGELOG.md / Known Bugs. The roundtrip must be byte-for-byte lossless.

#[cfg(feature = "bmp")]
fn bmp_gray8_roundtrip(w: u32, h: u32) {
    // Non-symmetric content so any spurious flip/scramble is detectable.
    let pixels: Vec<u8> = (0..w * h).map(|i| (i % 251) as u8).collect();
    let encoded = crate::pixel_fixtures::encode_bmp(
        &pixels,
        w,
        h,
        zenpixels::SampleLayout::GRAY8,
        Unstoppable,
    )
    .unwrap();

    // Exercise the explicit palette and historical implicit ramp independently.
    let view =
        crate::pixel_fixtures::view(&pixels, w, h, zenpixels::PixelFormat::GRAY8_SRGB).unwrap();
    let implicit_cfg = BmpEncoderConfig::new().with_gray_encoding(BmpGrayEncoding::Implicit);
    let implicit = encode_bmp(view, &implicit_cfg, Unstoppable).unwrap();
    assert_eq!(
        decode_bmp(&encoded, &BmpDecoderConfig::new(), Unstoppable)
            .unwrap()
            .as_view()
            .as_contiguous_bytes()
            .unwrap(),
        pixels
            .iter()
            .flat_map(|&gray| [gray; 3])
            .collect::<Vec<_>>(),
    );

    let decoded = decode_bmp(&implicit, &BmpDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!(decoded.format().layout(), zenpixels::SampleLayout::GRAY8);
    assert_eq!(decoded.width(), w);
    assert_eq!(decoded.height(), h);
    // Known-value check: decode must reproduce the exact top-down pixels we
    // encoded — proves decode is fixed, not merely self-consistent.
    assert_eq!(
        decoded.as_view().as_contiguous_bytes().unwrap(),
        &pixels[..],
        "Gray8 {w}x{h} decode did not reproduce encoded pixels"
    );

    // Lossless roundtrip: decode(encode(decode(x))) == decode(x).
    let p1 = decoded.as_view().as_contiguous_bytes().unwrap();
    let re = encode_bmp(decoded.as_view(), &implicit_cfg, Unstoppable).unwrap();
    let d2 = decode_bmp(&re, &BmpDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!(
        d2.as_view().as_contiguous_bytes().unwrap(),
        p1,
        "Gray8 {w}x{h} roundtrip not lossless"
    );
}

#[cfg(feature = "bmp")]
#[test]
fn bmp_roundtrip_gray8_odd_width_tall() {
    // Mirrors the fuzz crash input class: odd width, bottom-up, no palette.
    bmp_gray8_roundtrip(127, 64);
}

#[cfg(feature = "bmp")]
#[test]
fn bmp_roundtrip_gray8_even_width() {
    bmp_gray8_roundtrip(128, 64);
}

#[cfg(feature = "bmp")]
#[test]
fn bmp_roundtrip_gray8_tiny_odd() {
    // Tiny odd width exercises the 3-byte-group remainder that the old swap
    // silently dropped.
    bmp_gray8_roundtrip(5, 3);
}

#[cfg(feature = "bmp")]
#[test]
fn bmp_roundtrip_gray8_short_wide() {
    bmp_gray8_roundtrip(31, 2);
}

// ── 8bpp paletted roundtrip regression ──────────────────────────────
//
// Finding #1 class: a valid paletted 8bpp BMP with an odd width. zenbitmaps
// decodes paletted BMPs to Rgb8; the re-encode is 24-bit, so this exercises
// the paletted decode and the shared 8/24-bit scanline reader together.

#[cfg(feature = "bmp")]
fn make_paletted_bmp(indices: &[u8], w: u32, h: u32, palette: &[[u8; 3]]) -> Vec<u8> {
    let wu = w as usize;
    let hu = h as usize;
    let ncolors = palette.len();
    let row_stride = (wu + 3) & !3;
    let pixel_data_size = row_stride * hu;
    let palette_bytes = ncolors * 4;
    let data_offset = 14 + 40 + palette_bytes;
    let file_size = data_offset + pixel_data_size;

    let mut out = Vec::with_capacity(file_size);
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&(file_size as u32).to_le_bytes());
    out.extend_from_slice(&[0u8; 4]);
    out.extend_from_slice(&(data_offset as u32).to_le_bytes());
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&(w as i32).to_le_bytes());
    out.extend_from_slice(&(h as i32).to_le_bytes()); // positive = bottom-up
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&8u16.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes()); // BI_RGB
    out.extend_from_slice(&(pixel_data_size as u32).to_le_bytes());
    out.extend_from_slice(&2835u32.to_le_bytes());
    out.extend_from_slice(&2835u32.to_le_bytes());
    out.extend_from_slice(&(ncolors as u32).to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    // Palette: B, G, R, reserved per entry.
    for c in palette {
        out.push(c[2]);
        out.push(c[1]);
        out.push(c[0]);
        out.push(0);
    }
    // Pixel data: bottom-up, rows padded to a multiple of 4 bytes.
    let pad = row_stride - wu;
    for row in (0..hu).rev() {
        let start = row * wu;
        out.extend_from_slice(&indices[start..start + wu]);
        out.extend(core::iter::repeat_n(0u8, pad));
    }
    out
}

#[cfg(feature = "bmp")]
#[test]
fn bmp_roundtrip_paletted8_odd_width() {
    let (w, h) = (127u32, 64u32);
    // 252-entry palette (matches the finding #1 input class).
    let palette: Vec<[u8; 3]> = (0..252u16)
        .map(|i| {
            [
                (i % 256) as u8,
                ((i * 3) % 256) as u8,
                ((i * 7) % 256) as u8,
            ]
        })
        .collect();
    let indices: Vec<u8> = (0..w * h).map(|i| (i % 252) as u8).collect();
    let bmp = make_paletted_bmp(&indices, w, h, &palette);

    // Expected top-down RGB pixels.
    let mut expected = Vec::with_capacity(indices.len() * 3);
    for &i in &indices {
        expected.extend_from_slice(&palette[i as usize]);
    }

    let decoded = decode_bmp(&bmp, &BmpDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!(decoded.format().layout(), zenpixels::SampleLayout::RGB8);
    assert_eq!(decoded.width(), w);
    assert_eq!(decoded.height(), h);
    assert_eq!(
        decoded.as_view().as_contiguous_bytes().unwrap(),
        &expected[..],
        "paletted8 {w}x{h} decode did not reproduce expected RGB"
    );

    // Lossless roundtrip via Rgb8 -> 24bpp -> Rgb8.
    let p1: Vec<u8> = decoded.as_view().as_contiguous_bytes().unwrap().to_vec();
    let re =
        crate::pixel_fixtures::encode_bmp(&p1, w, h, zenpixels::SampleLayout::RGB8, Unstoppable)
            .unwrap();
    let d2 = decode_bmp(&re, &BmpDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!(
        d2.as_view().as_contiguous_bytes().unwrap(),
        &p1[..],
        "paletted8 {w}x{h} roundtrip not lossless"
    );
}

#[cfg(feature = "pnm")]
#[test]
fn crafted_p3_oversized_dimensions_returns_error() {
    // Fuzz-found crash artifact: P3 header with width=424011, causing OOM
    // from unbounded Vec::with_capacity before the hard cap was added.
    let artifact: &[u8] = &[
        0x50, 0x33, 0x34, 0x32, 0x34, 0x30, 0x31, 0x31, 0x23, 0x23, 0x50, 0x35, 0x32, 0x31, 0x31,
        0x30, 0x50, 0x35, 0x32, 0x31, 0x31, 0x30, 0x31, 0x31, 0x30, 0x0a, 0x30, 0x31, 0x31, 0x32,
        0x31, 0x31, 0x30, 0x0a, 0x30, 0x31, 0x31, 0x32, 0x32, 0x50, 0x32, 0x00, 0x35, 0x32, 0x31,
        0x31, 0x30, 0x31, 0x31, 0x30, 0x0a, 0x30, 0x31, 0x31, 0x32, 0x32, 0x32, 0x32, 0x32, 0x30,
        0x30, 0x30,
    ];
    let result = decode(artifact, Unstoppable);
    assert!(
        result.is_err(),
        "crafted P3 with huge dimensions must return error, not OOM"
    );
}

#[cfg(feature = "pnm")]
#[test]
fn limits_reject_large() {
    let encoded = crate::pixel_fixtures::encode_ppm(
        &[255u8; 6],
        1,
        2,
        zenpixels::SampleLayout::RGB8,
        Unstoppable,
    )
    .unwrap();
    let limits = Limits {
        max_pixels: Some(1),
        ..Default::default()
    };
    let result = decode_with_limits(&encoded, &limits, Unstoppable);
    assert!(result.is_err());
    match result.unwrap_err().error() {
        BitmapError::LimitExceeded(_) => {}
        other => panic!("expected LimitExceeded, got {other:?}"),
    }
}

#[cfg(feature = "pnm")]
#[test]
fn detect_format_pnm() {
    let ppm = crate::pixel_fixtures::encode_ppm(
        &[255u8; 6],
        2,
        1,
        zenpixels::SampleLayout::RGB8,
        Unstoppable,
    )
    .unwrap();
    assert_eq!(detect_format(&ppm), Some(ImageFormat::Pnm));

    let pgm = crate::pixel_fixtures::encode_pgm(
        &[128u8; 4],
        2,
        2,
        zenpixels::SampleLayout::GRAY8,
        Unstoppable,
    )
    .unwrap();
    assert_eq!(detect_format(&pgm), Some(ImageFormat::Pnm));

    let pam = crate::pixel_fixtures::encode_pam(
        &[0u8; 4],
        1,
        1,
        zenpixels::SampleLayout::RGBA8,
        Unstoppable,
    )
    .unwrap();
    assert_eq!(detect_format(&pam), Some(ImageFormat::Pnm));

    let pfm = crate::pixel_fixtures::encode_pfm(
        bytemuck::bytes_of(&0f32),
        1,
        1,
        zenpixels::SampleLayout::GRAYF32,
        Unstoppable,
    )
    .unwrap();
    assert_eq!(detect_format(&pfm), Some(ImageFormat::Pnm));
}

#[cfg(feature = "farbfeld")]
#[test]
fn detect_format_farbfeld() {
    let ff = crate::pixel_fixtures::encode_farbfeld(
        bytemuck::bytes_of(&[0u16; 4]),
        1,
        1,
        zenpixels::SampleLayout::RGBA16,
        Unstoppable,
    )
    .unwrap();
    assert_eq!(detect_format(&ff), Some(ImageFormat::Farbfeld));
}

#[cfg(feature = "bmp")]
#[test]
fn detect_format_bmp() {
    let bmp = crate::pixel_fixtures::encode_bmp(
        &[255u8; 3],
        1,
        1,
        zenpixels::SampleLayout::RGB8,
        Unstoppable,
    )
    .unwrap();
    assert_eq!(detect_format(&bmp), Some(ImageFormat::Bmp));
}

#[test]
fn detect_format_unknown() {
    assert_eq!(detect_format(&[]), None);
    assert_eq!(detect_format(&[0]), None);
    assert_eq!(detect_format(b"JPEG"), None);
}

#[test]
fn decode_unrecognized_format() {
    let result = decode(b"NOTAFORMAT", Unstoppable);
    assert!(matches!(
        result.as_ref().map_err(|e| e.error()),
        Err(BitmapError::UnrecognizedFormat)
    ));
}

#[cfg(feature = "pnm")]
#[test]
fn pam_encode_bgra8() {
    // BGRA pixels: blue=100, green=150, red=200, alpha=255
    let bgra = vec![100u8, 150, 200, 255];
    let encoded =
        crate::pixel_fixtures::encode_pam(&bgra, 1, 1, zenpixels::SampleLayout::BGRA8, Unstoppable)
            .unwrap();
    let decoded = decode(&encoded, Unstoppable).unwrap();
    assert_eq!(decoded.format().layout(), zenpixels::SampleLayout::RGBA8);
    // Should be swizzled to RGBA: red=200, green=150, blue=100, alpha=255
    assert_eq!(
        decoded.as_view().as_contiguous_bytes().unwrap(),
        &[200, 150, 100, 255]
    );
}

#[cfg(feature = "pnm")]
#[test]
fn pam_encode_bgrx8() {
    // BGRX pixels: blue=50, green=100, red=150, x=0 (padding)
    let bgrx = vec![50u8, 100, 150, 0];
    let encoded =
        crate::pixel_fixtures::encode_pam(&bgrx, 1, 1, zenpixels::SampleLayout::BGRX8, Unstoppable)
            .unwrap();
    let decoded = decode(&encoded, Unstoppable).unwrap();
    assert_eq!(decoded.format().layout(), zenpixels::SampleLayout::RGBA8);
    // Should be swizzled to RGBA with A=255
    assert_eq!(
        decoded.as_view().as_contiguous_bytes().unwrap(),
        &[150, 100, 50, 255]
    );
}

#[cfg(feature = "pnm")]
#[test]
fn pam_encode_bgr8() {
    // BGR pixels: blue=10, green=20, red=30
    let bgr = vec![10u8, 20, 30];
    let encoded =
        crate::pixel_fixtures::encode_pam(&bgr, 1, 1, zenpixels::SampleLayout::BGR8, Unstoppable)
            .unwrap();
    let decoded = decode(&encoded, Unstoppable).unwrap();
    assert_eq!(decoded.format().layout(), zenpixels::SampleLayout::RGB8);
    // Should be swizzled to RGB
    assert_eq!(
        decoded.as_view().as_contiguous_bytes().unwrap(),
        &[30, 20, 10]
    );
}

#[cfg(feature = "farbfeld")]
#[test]
fn farbfeld_encode_bgra8() {
    // BGRA: blue=100, green=150, red=200, alpha=255
    let bgra = vec![100u8, 150, 200, 255];
    let encoded = crate::pixel_fixtures::encode_farbfeld(
        &bgra,
        1,
        1,
        zenpixels::SampleLayout::BGRA8,
        Unstoppable,
    )
    .unwrap();
    // Decode and verify channel order
    let decoded = decode_farbfeld(&encoded, &FarbfeldDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!(decoded.format().layout(), zenpixels::SampleLayout::RGBA16);
    let px = decoded.as_view().as_contiguous_bytes().unwrap();
    // RGBA16 big-endian: R=200*257, G=150*257, B=100*257, A=255*257
    let r = u16::from_be_bytes([px[0], px[1]]);
    let g = u16::from_be_bytes([px[2], px[3]]);
    let b = u16::from_be_bytes([px[4], px[5]]);
    let a = u16::from_be_bytes([px[6], px[7]]);
    assert_eq!(r, 200 * 257);
    assert_eq!(g, 150 * 257);
    assert_eq!(b, 100 * 257);
    assert_eq!(a, 255 * 257);
}

#[cfg(feature = "farbfeld")]
#[test]
fn farbfeld_encode_bgrx8_ignores_padding_across_rows() {
    let pixels = [5, 20, 120, 0, 11, 29, 90, 127];
    let encoded = crate::pixel_fixtures::encode_farbfeld(
        &pixels,
        1,
        2,
        zenpixels::SampleLayout::BGRX8,
        Unstoppable,
    )
    .unwrap();
    assert_eq!(
        &encoded[16..],
        &[
            120, 120, 20, 20, 5, 5, 255, 255, 90, 90, 29, 29, 11, 11, 255, 255
        ]
    );
}

#[cfg(feature = "farbfeld")]
#[test]
fn farbfeld_encode_bgr8() {
    // BGR: blue=10, green=20, red=30
    let bgr = vec![10u8, 20, 30];
    let encoded = crate::pixel_fixtures::encode_farbfeld(
        &bgr,
        1,
        1,
        zenpixels::SampleLayout::BGR8,
        Unstoppable,
    )
    .unwrap();
    let decoded = decode_farbfeld(&encoded, &FarbfeldDecoderConfig::new(), Unstoppable).unwrap();
    let px = decoded.as_view().as_contiguous_bytes().unwrap();
    let r = u16::from_be_bytes([px[0], px[1]]);
    let g = u16::from_be_bytes([px[2], px[3]]);
    let b = u16::from_be_bytes([px[4], px[5]]);
    let a = u16::from_be_bytes([px[6], px[7]]);
    assert_eq!(r, 30 * 257);
    assert_eq!(g, 20 * 257);
    assert_eq!(b, 10 * 257);
    assert_eq!(a, 65535);
}

#[cfg(feature = "qoi")]
#[test]
fn qoi_roundtrip_rgb8() {
    let pixels = vec![
        255, 0, 0, 0, 255, 0, 0, 0, 255, 128, 128, 128, 64, 64, 64, 0, 0, 0,
    ];
    let encoded = crate::pixel_fixtures::encode_qoi(
        &pixels,
        3,
        2,
        zenpixels::SampleLayout::RGB8,
        Unstoppable,
    )
    .unwrap();
    assert_eq!(&encoded[..4], b"qoif");

    let decoded = decode_qoi(&encoded, &QoiDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!(decoded.width(), 3);
    assert_eq!(decoded.height(), 2);
    assert_eq!(decoded.format().layout(), zenpixels::SampleLayout::RGB8);
    assert_eq!(
        decoded.as_view().as_contiguous_bytes().unwrap(),
        &pixels[..]
    );

    // Auto-detect
    let auto = decode(&encoded, Unstoppable).unwrap();
    assert_eq!(auto.as_view().as_contiguous_bytes().unwrap(), &pixels[..]);
}

#[cfg(feature = "qoi")]
#[test]
fn qoi_roundtrip_rgba8() {
    let pixels = vec![
        255, 0, 0, 255, 0, 255, 0, 128, 0, 0, 255, 64, 128, 128, 128, 255,
    ];
    let encoded = crate::pixel_fixtures::encode_qoi(
        &pixels,
        2,
        2,
        zenpixels::SampleLayout::RGBA8,
        Unstoppable,
    )
    .unwrap();
    let decoded = decode_qoi(&encoded, &QoiDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!(decoded.format().layout(), zenpixels::SampleLayout::RGBA8);
    assert_eq!(
        decoded.as_view().as_contiguous_bytes().unwrap(),
        &pixels[..]
    );
}

#[cfg(feature = "qoi")]
#[test]
fn qoi_roundtrip_bgra8() {
    // BGRA: blue=100, green=150, red=200, alpha=255
    let bgra = vec![100u8, 150, 200, 255];
    let encoded =
        crate::pixel_fixtures::encode_qoi(&bgra, 1, 1, zenpixels::SampleLayout::BGRA8, Unstoppable)
            .unwrap();
    let decoded = decode_qoi(&encoded, &QoiDecoderConfig::new(), Unstoppable).unwrap();
    #[cfg(not(feature = "convert"))]
    {
        // Without `convert` compaction, QOI stores RGBA and decodes RGBA.
        assert_eq!(decoded.format().layout(), zenpixels::SampleLayout::RGBA8);
        assert_eq!(
            decoded.as_view().as_contiguous_bytes().unwrap(),
            &[200, 150, 100, 255]
        );
    }
    #[cfg(feature = "convert")]
    {
        // With `convert`, dead alpha (a=255) compacts to 3-channel RGB8.
        assert_eq!(decoded.format().layout(), zenpixels::SampleLayout::RGB8);
        assert_eq!(
            decoded.as_view().as_contiguous_bytes().unwrap(),
            &[200, 150, 100]
        );
        // Live alpha stays RGBA8 with swizzled R/G/B/A.
        let bgra_live = vec![100u8, 150, 200, 128];
        let enc_live = crate::pixel_fixtures::encode_qoi(
            &bgra_live,
            1,
            1,
            zenpixels::SampleLayout::BGRA8,
            Unstoppable,
        )
        .unwrap();
        let dec_live = decode_qoi(&enc_live, &QoiDecoderConfig::new(), Unstoppable).unwrap();
        assert_eq!(dec_live.format().layout(), zenpixels::SampleLayout::RGBA8);
        assert_eq!(
            dec_live.as_view().as_contiguous_bytes().unwrap(),
            &[200, 150, 100, 128]
        );
    }
}

#[cfg(feature = "qoi")]
#[test]
fn qoi_limits_reject() {
    let pixels = vec![0u8; 100 * 100 * 3];
    let encoded = crate::pixel_fixtures::encode_qoi(
        &pixels,
        100,
        100,
        zenpixels::SampleLayout::RGB8,
        Unstoppable,
    )
    .unwrap();
    let limits = Limits {
        max_pixels: Some(50),
        ..Default::default()
    };
    let result = decode_qoi(
        &encoded,
        &QoiDecoderConfig::new().with_limits(limits),
        Unstoppable,
    );
    assert!(matches!(
        result
            .as_ref()
            .err()
            .and_then(crate::pixel_fixtures::bitmap_error),
        Some(BitmapError::LimitExceeded(_))
    ));
}

// ── QOI_OP_RUN run-clamp regression ──────────────────────────────────
//
// Regression for a decode panic ("mid > len") on spec-valid QOI files: a
// `QOI_OP_RUN` chunk whose run-length extends past the end of the output
// slice handed to the per-row decoder. zenbitmaps decodes one row at a time,
// so any run that legitimately crosses a row boundary used to panic. The fix
// is the `QOI_OP_RUN` clamp in the vendored `src/qoi/rapid_qoi/decode.rs`
// kernel. The byte fixtures below are tiny synthetic QOI images (each <32
// bytes), validated against the independent `qoi` crate; they are NOT corpus
// data.

// 4x4 solid red RGB: QOI_OP_RGB then one QOI_OP_RUN of 15 reaching the buffer
// edge (run starts at pixel 1 and spans rows 0..3). 27 bytes.
#[cfg(feature = "qoi")]
const QOI_RUN_RGB_4X4: &[u8] = &[
    0x71, 0x6f, 0x69, 0x66, 0x00, 0x00, 0x00, 0x04, 0x00, 0x00, 0x00, 0x04, 0x03, 0x00, 0xfe, 0xc8,
    0x1e, 0x1e, 0xce, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01,
];

// 4x4 solid RGBA (semi-transparent): QOI_OP_RGBA then QOI_OP_RUN of 15. 28 bytes.
#[cfg(feature = "qoi")]
const QOI_RUN_RGBA_4X4: &[u8] = &[
    0x71, 0x6f, 0x69, 0x66, 0x00, 0x00, 0x00, 0x04, 0x00, 0x00, 0x00, 0x04, 0x04, 0x00, 0xff, 0x0a,
    0x78, 0xf0, 0x80, 0xce, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01,
];

// 5x3 solid RGB encoded by the `qoi` crate (RGB chunk + run). 27 bytes.
#[cfg(feature = "qoi")]
const QOI_RUN_RGB_5X3: &[u8] = &[
    0x71, 0x6f, 0x69, 0x66, 0x00, 0x00, 0x00, 0x05, 0x00, 0x00, 0x00, 0x03, 0x03, 0x00, 0xfe, 0x0c,
    0xc8, 0x40, 0xcd, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01,
];

#[cfg(feature = "qoi")]
#[test]
fn qoi_decode_run_to_edge_rgb_no_panic() {
    // Previously panicked with "mid > len" in rapid-qoi's decode_range.
    let decoded = decode_qoi(QOI_RUN_RGB_4X4, &QoiDecoderConfig::new(), Unstoppable)
        .expect("must decode without panic");
    assert_eq!(decoded.width(), 4);
    assert_eq!(decoded.height(), 4);
    assert_eq!(decoded.format().layout(), zenpixels::SampleLayout::RGB8);
    let expected: Vec<u8> = std::iter::repeat_n([200u8, 30, 30], 16).flatten().collect();
    assert_eq!(
        decoded.as_view().as_contiguous_bytes().unwrap(),
        &expected[..]
    );

    // Auto-detect path must also be correct.
    let auto = decode(QOI_RUN_RGB_4X4, Unstoppable).unwrap();
    assert_eq!(auto.as_view().as_contiguous_bytes().unwrap(), &expected[..]);
}

#[cfg(feature = "qoi")]
#[test]
fn qoi_decode_run_to_edge_rgba_no_panic() {
    let decoded = decode_qoi(QOI_RUN_RGBA_4X4, &QoiDecoderConfig::new(), Unstoppable)
        .expect("must decode without panic");
    assert_eq!(decoded.width(), 4);
    assert_eq!(decoded.height(), 4);
    assert_eq!(decoded.format().layout(), zenpixels::SampleLayout::RGBA8);
    let expected: Vec<u8> = std::iter::repeat_n([10u8, 120, 240, 128], 16)
        .flatten()
        .collect();
    assert_eq!(
        decoded.as_view().as_contiguous_bytes().unwrap(),
        &expected[..]
    );
}

#[cfg(feature = "qoi")]
#[test]
fn qoi_decode_run_spans_rows_rgb() {
    // 5x3 image where a run crosses multiple row boundaries.
    let decoded = decode_qoi(QOI_RUN_RGB_5X3, &QoiDecoderConfig::new(), Unstoppable)
        .expect("must decode without panic");
    assert_eq!(decoded.width(), 5);
    assert_eq!(decoded.height(), 3);
    let expected: Vec<u8> = std::iter::repeat_n([12u8, 200, 64], 15).flatten().collect();
    assert_eq!(
        decoded.as_view().as_contiguous_bytes().unwrap(),
        &expected[..]
    );
}

#[cfg(feature = "qoi")]
#[test]
fn qoi_roundtrip_solid_run_heavy() {
    // Encode -> decode of a run-heavy (solid color) image: exercises the
    // encoder's run emission and the decoder's run clamping together.
    let (w, h) = (7u32, 5u32);
    let pixels: Vec<u8> = std::iter::repeat_n([42u8, 99, 200], (w * h) as usize)
        .flatten()
        .collect();
    let encoded = crate::pixel_fixtures::encode_qoi(
        &pixels,
        w,
        h,
        zenpixels::SampleLayout::RGB8,
        Unstoppable,
    )
    .unwrap();
    let decoded = decode_qoi(&encoded, &QoiDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!(decoded.width(), w);
    assert_eq!(decoded.height(), h);
    assert_eq!(
        decoded.as_view().as_contiguous_bytes().unwrap(),
        &pixels[..]
    );
}

#[cfg(feature = "qoi")]
#[test]
fn detect_format_qoi() {
    let pixels = vec![0u8; 3];
    let encoded = crate::pixel_fixtures::encode_qoi(
        &pixels,
        1,
        1,
        zenpixels::SampleLayout::RGB8,
        Unstoppable,
    )
    .unwrap();
    assert_eq!(detect_format(&encoded), Some(ImageFormat::Qoi));
}

// ── QOI edge cases ──────────────────────────────────────────────────

#[cfg(feature = "qoi")]
#[test]
fn qoi_1x1_rgb() {
    let pixels = vec![42u8, 99, 200];
    let encoded = crate::pixel_fixtures::encode_qoi(
        &pixels,
        1,
        1,
        zenpixels::SampleLayout::RGB8,
        Unstoppable,
    )
    .unwrap();
    let decoded = decode_qoi(&encoded, &QoiDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!(decoded.width(), 1);
    assert_eq!(decoded.height(), 1);
    assert_eq!(
        decoded.as_view().as_contiguous_bytes().unwrap(),
        &[42, 99, 200]
    );
}

#[cfg(feature = "qoi")]
#[test]
fn qoi_1x1_rgba() {
    let pixels = vec![10u8, 20, 30, 128];
    let encoded = crate::pixel_fixtures::encode_qoi(
        &pixels,
        1,
        1,
        zenpixels::SampleLayout::RGBA8,
        Unstoppable,
    )
    .unwrap();
    let decoded = decode_qoi(&encoded, &QoiDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!(decoded.format().layout(), zenpixels::SampleLayout::RGBA8);
    assert_eq!(
        decoded.as_view().as_contiguous_bytes().unwrap(),
        &[10, 20, 30, 128]
    );
}

#[cfg(feature = "qoi")]
#[test]
fn qoi_wide_image() {
    // 200x1 — single row, many pixels
    let pixels: Vec<u8> = (0..200u8).flat_map(|i| [i, 255 - i, i / 2]).collect();
    let encoded = crate::pixel_fixtures::encode_qoi(
        &pixels,
        200,
        1,
        zenpixels::SampleLayout::RGB8,
        Unstoppable,
    )
    .unwrap();
    let decoded = decode_qoi(&encoded, &QoiDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!(decoded.width(), 200);
    assert_eq!(decoded.height(), 1);
    assert_eq!(
        decoded.as_view().as_contiguous_bytes().unwrap(),
        &pixels[..]
    );
}

#[cfg(feature = "qoi")]
#[test]
fn qoi_tall_image() {
    // 1x200 — many rows, one pixel each
    let pixels: Vec<u8> = (0..200u8).flat_map(|i| [i, i, i]).collect();
    let encoded = crate::pixel_fixtures::encode_qoi(
        &pixels,
        1,
        200,
        zenpixels::SampleLayout::RGB8,
        Unstoppable,
    )
    .unwrap();
    let decoded = decode_qoi(&encoded, &QoiDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!(decoded.width(), 1);
    assert_eq!(decoded.height(), 200);
    assert_eq!(
        decoded.as_view().as_contiguous_bytes().unwrap(),
        &pixels[..]
    );
}

#[cfg(feature = "qoi")]
#[test]
fn qoi_large_enough_for_cancellation_check() {
    // 10x32 = 320 pixels, 32 rows — exercises the row%16==0 check path
    // Use varying pixel data (including non-opaque alpha so RGBA stays 4-channel
    // even under `convert` dead-alpha compaction).
    let pixels: Vec<u8> = (0..10 * 32)
        .flat_map(|i| {
            let v = (i % 256) as u8;
            [
                v,
                v.wrapping_mul(3),
                v.wrapping_mul(7),
                if i == 0 { 200 } else { 255 },
            ]
        })
        .collect();
    let encoded = crate::pixel_fixtures::encode_qoi(
        &pixels,
        10,
        32,
        zenpixels::SampleLayout::RGBA8,
        Unstoppable,
    )
    .unwrap();
    let decoded = decode_qoi(&encoded, &QoiDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!(
        decoded.as_view().as_contiguous_bytes().unwrap(),
        &pixels[..]
    );
}

// ── QOI encode layout coverage ──────────────────────────────────────

#[cfg(feature = "qoi")]
#[test]
fn qoi_encode_bgr8() {
    // BGR: blue=10, green=20, red=30
    let bgr = vec![10u8, 20, 30];
    let encoded =
        crate::pixel_fixtures::encode_qoi(&bgr, 1, 1, zenpixels::SampleLayout::BGR8, Unstoppable)
            .unwrap();
    let decoded = decode_qoi(&encoded, &QoiDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!(decoded.format().layout(), zenpixels::SampleLayout::RGB8);
    // Should be swizzled: R=30, G=20, B=10
    assert_eq!(
        decoded.as_view().as_contiguous_bytes().unwrap(),
        &[30, 20, 10]
    );
}

#[cfg(feature = "qoi")]
#[test]
fn qoi_encode_bgrx8() {
    // BGRX: blue=50, green=100, red=150, x=0 (padding)
    let bgrx = vec![50u8, 100, 150, 0];
    let encoded =
        crate::pixel_fixtures::encode_qoi(&bgrx, 1, 1, zenpixels::SampleLayout::BGRX8, Unstoppable)
            .unwrap();
    let decoded = decode_qoi(&encoded, &QoiDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!(decoded.format().layout(), zenpixels::SampleLayout::RGBA8);
    // Swizzled to RGBA with A=255
    assert_eq!(
        decoded.as_view().as_contiguous_bytes().unwrap(),
        &[150, 100, 50, 255]
    );
}

// ── QOI error handling ──────────────────────────────────────────────

#[cfg(feature = "qoi")]
#[test]
fn qoi_decode_empty_input() {
    let result = decode_qoi(&[], &QoiDecoderConfig::new(), Unstoppable);
    assert!(result.is_err());
}

#[cfg(feature = "qoi")]
#[test]
fn qoi_decode_truncated_header() {
    // Less than 14 bytes (QOI header size)
    let result = decode_qoi(b"qoif12345", &QoiDecoderConfig::new(), Unstoppable);
    assert!(result.is_err());
}

#[cfg(feature = "qoi")]
#[test]
fn qoi_decode_wrong_magic() {
    let result = decode_qoi(
        b"qoix\x00\x00\x00\x01\x00\x00\x00\x01\x03\x00",
        &QoiDecoderConfig::new(),
        Unstoppable,
    );
    assert!(result.is_err());
}

#[cfg(feature = "qoi")]
#[test]
fn qoi_decode_truncated_pixel_data() {
    // Valid header for 2x2 RGB but no pixel data after header
    let mut data = Vec::new();
    data.extend_from_slice(b"qoif");
    data.extend_from_slice(&2u32.to_be_bytes()); // width
    data.extend_from_slice(&2u32.to_be_bytes()); // height
    data.push(3); // channels = RGB
    data.push(0); // colorspace = sRGB
    // No pixel data — decoder should error
    let result = decode_qoi(&data, &QoiDecoderConfig::new(), Unstoppable);
    assert!(result.is_err());
}

#[cfg(feature = "qoi")]
#[test]
fn qoi_encode_unsupported_layout_gray8() {
    let result = crate::pixel_fixtures::encode_qoi(
        &[128u8],
        1,
        1,
        zenpixels::SampleLayout::GRAY8,
        Unstoppable,
    );
    #[cfg(not(feature = "convert"))]
    {
        let err = result.unwrap_err();
        assert!(matches!(
            crate::pixel_fixtures::bitmap_error(&err),
            Some(BitmapError::UnsupportedOperation(
                zencodec::UnsupportedOperation::PixelFormat
            ))
        ));
        assert!(err.to_string().contains("convert"));
    }
    #[cfg(feature = "convert")]
    {
        let encoded = result.expect("GRAY8 losslessly widens to RGB8 for QOI under convert");
        let decoded = decode_qoi(&encoded, &QoiDecoderConfig::new(), Unstoppable).unwrap();
        assert_eq!(decoded.as_view().row(0), &[128, 128, 128]);
    }
}

#[cfg(feature = "qoi")]
#[test]
fn qoi_encode_unsupported_layout_rgba16() {
    let result = crate::pixel_fixtures::encode_qoi(
        bytemuck::bytes_of(&[0u16; 4]),
        1,
        1,
        zenpixels::SampleLayout::RGBA16,
        Unstoppable,
    );
    assert!(matches!(
        result
            .as_ref()
            .err()
            .and_then(crate::pixel_fixtures::bitmap_error),
        Some(BitmapError::UnsupportedOperation(
            zencodec::UnsupportedOperation::PixelFormat
        ))
    ));
}

#[cfg(feature = "qoi")]
#[test]
fn qoi_encode_unsupported_layout_grayf32() {
    let result = crate::pixel_fixtures::encode_qoi(
        bytemuck::bytes_of(&0f32),
        1,
        1,
        zenpixels::SampleLayout::GRAYF32,
        Unstoppable,
    );
    assert!(matches!(
        result
            .as_ref()
            .err()
            .and_then(crate::pixel_fixtures::bitmap_error),
        Some(BitmapError::UnsupportedOperation(
            zencodec::UnsupportedOperation::PixelFormat
        ))
    ));
}

#[cfg(feature = "qoi")]
#[test]
fn qoi_encode_unsupported_layout_rgbf32() {
    let result = crate::pixel_fixtures::encode_qoi(
        bytemuck::bytes_of(&[0f32; 3]),
        1,
        1,
        zenpixels::SampleLayout::RGBF32,
        Unstoppable,
    );
    assert!(matches!(
        result
            .as_ref()
            .err()
            .and_then(crate::pixel_fixtures::bitmap_error),
        Some(BitmapError::UnsupportedOperation(
            zencodec::UnsupportedOperation::PixelFormat
        ))
    ));
}

#[cfg(feature = "qoi")]
#[test]
fn qoi_encode_buffer_too_small() {
    // Claim 2x2 RGB (12 bytes needed) but only provide 6
    let result = crate::pixel_fixtures::encode_qoi(
        &[0u8; 6],
        2,
        2,
        zenpixels::SampleLayout::RGB8,
        Unstoppable,
    );
    assert!(matches!(
        result
            .as_ref()
            .err()
            .and_then(crate::pixel_fixtures::bitmap_error),
        Some(BitmapError::BufferTooSmall { .. })
    ));
}

// ── QOI limit variants ──────────────────────────────────────────────

#[cfg(feature = "qoi")]
#[test]
fn qoi_limits_max_width() {
    let pixels = vec![0u8; 100 * 10 * 3];
    let encoded = crate::pixel_fixtures::encode_qoi(
        &pixels,
        100,
        10,
        zenpixels::SampleLayout::RGB8,
        Unstoppable,
    )
    .unwrap();
    let limits = Limits {
        max_width: Some(50),
        ..Default::default()
    };
    let result = decode_qoi(
        &encoded,
        &QoiDecoderConfig::new().with_limits(limits),
        Unstoppable,
    );
    assert!(matches!(
        result
            .as_ref()
            .err()
            .and_then(crate::pixel_fixtures::bitmap_error),
        Some(BitmapError::LimitExceeded(_))
    ));
}

#[cfg(feature = "qoi")]
#[test]
fn qoi_limits_max_height() {
    let pixels = vec![0u8; 10 * 100 * 3];
    let encoded = crate::pixel_fixtures::encode_qoi(
        &pixels,
        10,
        100,
        zenpixels::SampleLayout::RGB8,
        Unstoppable,
    )
    .unwrap();
    let limits = Limits {
        max_height: Some(50),
        ..Default::default()
    };
    let result = decode_qoi(
        &encoded,
        &QoiDecoderConfig::new().with_limits(limits),
        Unstoppable,
    );
    assert!(matches!(
        result
            .as_ref()
            .err()
            .and_then(crate::pixel_fixtures::bitmap_error),
        Some(BitmapError::LimitExceeded(_))
    ));
}

#[cfg(feature = "qoi")]
#[test]
fn qoi_limits_max_memory() {
    let pixels = vec![0u8; 100 * 100 * 3];
    let encoded = crate::pixel_fixtures::encode_qoi(
        &pixels,
        100,
        100,
        zenpixels::SampleLayout::RGB8,
        Unstoppable,
    )
    .unwrap();
    let limits = Limits {
        max_memory_bytes: Some(100), // way too small for 30000 bytes output
        ..Default::default()
    };
    let result = decode_qoi(
        &encoded,
        &QoiDecoderConfig::new().with_limits(limits),
        Unstoppable,
    );
    assert!(matches!(
        result
            .as_ref()
            .err()
            .and_then(crate::pixel_fixtures::bitmap_error),
        Some(BitmapError::LimitExceeded(_))
    ));
}

// ── QOI cancellation ────────────────────────────────────────────────

#[cfg(feature = "qoi")]
#[test]
fn qoi_decode_cancellation() {
    struct AlreadyStopped;
    impl enough::Stop for AlreadyStopped {
        fn check(&self) -> core::result::Result<(), enough::StopReason> {
            Err(enough::StopReason::Cancelled)
        }
    }

    let pixels = vec![0u8; 10 * 32 * 3]; // 32 rows to hit the row%16 check
    let encoded = crate::pixel_fixtures::encode_qoi(
        &pixels,
        10,
        32,
        zenpixels::SampleLayout::RGB8,
        Unstoppable,
    )
    .unwrap();

    let result = decode_qoi(&encoded, &QoiDecoderConfig::new(), AlreadyStopped);
    assert!(matches!(
        result
            .as_ref()
            .err()
            .and_then(crate::pixel_fixtures::bitmap_error),
        Some(BitmapError::Cancelled(_))
    ));
}

#[cfg(feature = "qoi")]
#[test]
fn qoi_encode_cancellation() {
    struct AlreadyStopped;
    impl enough::Stop for AlreadyStopped {
        fn check(&self) -> core::result::Result<(), enough::StopReason> {
            Err(enough::StopReason::Cancelled)
        }
    }

    let pixels = vec![0u8; 10 * 32 * 3];
    let result = crate::pixel_fixtures::encode_qoi(
        &pixels,
        10,
        32,
        zenpixels::SampleLayout::RGB8,
        AlreadyStopped,
    );
    assert!(matches!(
        result
            .as_ref()
            .err()
            .and_then(crate::pixel_fixtures::bitmap_error),
        Some(BitmapError::Cancelled(_))
    ));
}

// ── QOI auto-detect decode ──────────────────────────────────────────

#[cfg(feature = "qoi")]
#[test]
fn qoi_auto_detect_decode() {
    let pixels = vec![255u8, 0, 0, 0, 255, 0];
    let encoded = crate::pixel_fixtures::encode_qoi(
        &pixels,
        2,
        1,
        zenpixels::SampleLayout::RGB8,
        Unstoppable,
    )
    .unwrap();
    // decode() should auto-detect QOI from magic and dispatch
    let decoded = decode(&encoded, Unstoppable).unwrap();
    assert_eq!(decoded.format().layout(), zenpixels::SampleLayout::RGB8);
    assert_eq!(
        decoded.as_view().as_contiguous_bytes().unwrap(),
        &pixels[..]
    );
}

#[cfg(feature = "qoi")]
#[test]
fn qoi_auto_detect_with_limits() {
    let pixels = vec![0u8; 3];
    let encoded = crate::pixel_fixtures::encode_qoi(
        &pixels,
        1,
        1,
        zenpixels::SampleLayout::RGB8,
        Unstoppable,
    )
    .unwrap();
    let limits = Limits {
        max_pixels: Some(100),
        ..Default::default()
    };
    let decoded = decode_with_limits(&encoded, &limits, Unstoppable).unwrap();
    assert_eq!(decoded.width(), 1);
}

#[cfg(feature = "pnm")]
#[test]
fn into_owned_works() {
    let pixels = vec![1u8, 2, 3];
    let encoded = crate::pixel_fixtures::encode_pgm(
        &pixels,
        1,
        3,
        zenpixels::SampleLayout::GRAY8,
        Unstoppable,
    )
    .unwrap();
    let decoded = decode(&encoded, Unstoppable).unwrap();
    assert!(decoded.is_borrowed());
    let original = decoded.as_view().as_contiguous_bytes().unwrap().as_ptr();
    let owned = decoded.into_owned().unwrap();
    let owned_bytes = owned.as_view().as_contiguous_bytes().unwrap();
    assert_ne!(owned_bytes.as_ptr(), original);
    assert_eq!(owned_bytes, &[1, 2, 3]);
}

// ── TGA tests ──────────────────────────────────────────────────────

#[cfg(feature = "tga")]
#[test]
fn tga_roundtrip_rgb8() {
    // 3x2 checkerboard
    let pixels = vec![
        255, 0, 0, 0, 255, 0, 0, 0, 255, 128, 128, 128, 64, 64, 64, 0, 0, 0,
    ];
    let encoded = crate::pixel_fixtures::encode_tga(
        &pixels,
        3,
        2,
        zenpixels::SampleLayout::RGB8,
        Unstoppable,
    )
    .unwrap();
    let decoded = decode_tga(&encoded, &TgaDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!(decoded.width(), 3);
    assert_eq!(decoded.height(), 2);
    assert_eq!(decoded.format().layout(), zenpixels::SampleLayout::RGB8);
    assert_eq!(
        decoded.as_view().as_contiguous_bytes().unwrap(),
        &pixels[..]
    );
}

#[cfg(feature = "tga")]
#[test]
fn tga_roundtrip_rgba8() {
    let pixels = vec![
        255, 0, 0, 255, 0, 255, 0, 128, 0, 0, 255, 64, 128, 128, 128, 255,
    ];
    let encoded = crate::pixel_fixtures::encode_tga(
        &pixels,
        2,
        2,
        zenpixels::SampleLayout::RGBA8,
        Unstoppable,
    )
    .unwrap();
    let decoded = decode_tga(&encoded, &TgaDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!(decoded.width(), 2);
    assert_eq!(decoded.height(), 2);
    assert_eq!(decoded.format().layout(), zenpixels::SampleLayout::RGBA8);
    assert_eq!(
        decoded.as_view().as_contiguous_bytes().unwrap(),
        &pixels[..]
    );
}

#[cfg(feature = "tga")]
#[test]
fn tga_roundtrip_gray8() {
    let pixels = vec![0, 64, 128, 192, 255, 100];
    let encoded = crate::pixel_fixtures::encode_tga(
        &pixels,
        3,
        2,
        zenpixels::SampleLayout::GRAY8,
        Unstoppable,
    )
    .unwrap();
    let decoded = decode_tga(&encoded, &TgaDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!(decoded.width(), 3);
    assert_eq!(decoded.height(), 2);
    assert_eq!(decoded.format().layout(), zenpixels::SampleLayout::GRAY8);
    assert_eq!(
        decoded.as_view().as_contiguous_bytes().unwrap(),
        &pixels[..]
    );
}

#[cfg(feature = "tga")]
#[test]
fn tga_1x1() {
    // Minimal image — single RGB pixel
    let pixels = vec![42u8, 99, 200];
    let encoded = crate::pixel_fixtures::encode_tga(
        &pixels,
        1,
        1,
        zenpixels::SampleLayout::RGB8,
        Unstoppable,
    )
    .unwrap();
    let decoded = decode_tga(&encoded, &TgaDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!(decoded.width(), 1);
    assert_eq!(decoded.height(), 1);
    assert_eq!(decoded.format().layout(), zenpixels::SampleLayout::RGB8);
    assert_eq!(
        decoded.as_view().as_contiguous_bytes().unwrap(),
        &[42, 99, 200]
    );
}

#[cfg(feature = "tga")]
#[test]
fn tga_encode_bgr8() {
    // BGR input — TGA stores BGR natively, so encode is direct copy
    let bgr = vec![10u8, 20, 30]; // B=10, G=20, R=30
    let encoded =
        crate::pixel_fixtures::encode_tga(&bgr, 1, 1, zenpixels::SampleLayout::BGR8, Unstoppable)
            .unwrap();
    // Decode gives RGB
    let decoded = decode_tga(&encoded, &TgaDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!(decoded.format().layout(), zenpixels::SampleLayout::RGB8);
    // Should be swizzled to RGB: R=30, G=20, B=10
    assert_eq!(
        decoded.as_view().as_contiguous_bytes().unwrap(),
        &[30, 20, 10]
    );
}

#[cfg(feature = "tga")]
#[test]
fn tga_encode_bgra8() {
    // BGRA input — TGA stores BGRA natively
    let bgra = vec![100u8, 150, 200, 255]; // B=100, G=150, R=200, A=255
    let encoded =
        crate::pixel_fixtures::encode_tga(&bgra, 1, 1, zenpixels::SampleLayout::BGRA8, Unstoppable)
            .unwrap();
    let decoded = decode_tga(&encoded, &TgaDecoderConfig::new(), Unstoppable).unwrap();
    #[cfg(not(feature = "convert"))]
    {
        assert_eq!(decoded.format().layout(), zenpixels::SampleLayout::RGBA8);
        assert_eq!(
            decoded.as_view().as_contiguous_bytes().unwrap(),
            &[200, 150, 100, 255]
        );
    }
    #[cfg(feature = "convert")]
    {
        // Dead alpha compacts to 24-bit RGB8 under `convert`.
        assert_eq!(decoded.format().layout(), zenpixels::SampleLayout::RGB8);
        assert_eq!(
            decoded.as_view().as_contiguous_bytes().unwrap(),
            &[200, 150, 100]
        );
        // Live alpha stays 32-bit RGBA8 with swizzled R/G/B/A.
        let bgra_live = vec![100u8, 150, 200, 128];
        let enc_live = crate::pixel_fixtures::encode_tga(
            &bgra_live,
            1,
            1,
            zenpixels::SampleLayout::BGRA8,
            Unstoppable,
        )
        .unwrap();
        let dec_live = decode_tga(&enc_live, &TgaDecoderConfig::new(), Unstoppable).unwrap();
        assert_eq!(dec_live.format().layout(), zenpixels::SampleLayout::RGBA8);
        assert_eq!(
            dec_live.as_view().as_contiguous_bytes().unwrap(),
            &[200, 150, 100, 128]
        );
    }
}

#[cfg(feature = "tga")]
#[test]
fn tga_limits_reject() {
    let pixels = vec![0u8; 100 * 100 * 3];
    let encoded = crate::pixel_fixtures::encode_tga(
        &pixels,
        100,
        100,
        zenpixels::SampleLayout::RGB8,
        Unstoppable,
    )
    .unwrap();
    let limits = Limits {
        max_pixels: Some(50),
        ..Default::default()
    };
    let result = decode_tga(
        &encoded,
        &TgaDecoderConfig::new().with_limits(limits),
        Unstoppable,
    );
    assert!(matches!(
        result
            .as_ref()
            .err()
            .and_then(crate::pixel_fixtures::bitmap_error),
        Some(BitmapError::LimitExceeded(_))
    ));
}

#[cfg(feature = "tga")]
#[test]
fn tga_decode_empty() {
    let result = decode_tga(&[], &TgaDecoderConfig::new(), Unstoppable);
    assert!(result.is_err());
}

#[cfg(feature = "tga")]
#[test]
fn tga_decode_truncated() {
    // Valid-looking header but no pixel data
    let mut data = vec![0u8; 18];
    data[2] = 2; // image_type = truecolor
    data[12] = 10; // width = 10
    data[14] = 10; // height = 10
    data[16] = 24; // pixel_depth = 24
    let result = decode_tga(&data, &TgaDecoderConfig::new(), Unstoppable);
    assert!(result.is_err());
}

#[cfg(feature = "tga")]
#[test]
fn tga_encode_unsupported_layout() {
    let result = crate::pixel_fixtures::encode_tga(
        bytemuck::bytes_of(&[0f32; 3]),
        1,
        1,
        zenpixels::SampleLayout::RGBF32,
        Unstoppable,
    );
    assert!(matches!(
        result
            .as_ref()
            .err()
            .and_then(crate::pixel_fixtures::bitmap_error),
        Some(BitmapError::UnsupportedOperation(
            zencodec::UnsupportedOperation::PixelFormat
        ))
    ));

    let result = crate::pixel_fixtures::encode_tga(
        bytemuck::bytes_of(&[0u16; 4]),
        1,
        1,
        zenpixels::SampleLayout::RGBA16,
        Unstoppable,
    );
    assert!(matches!(
        result
            .as_ref()
            .err()
            .and_then(crate::pixel_fixtures::bitmap_error),
        Some(BitmapError::UnsupportedOperation(
            zencodec::UnsupportedOperation::PixelFormat
        ))
    ));

    let result = crate::pixel_fixtures::encode_tga(
        bytemuck::bytes_of(&0f32),
        1,
        1,
        zenpixels::SampleLayout::GRAYF32,
        Unstoppable,
    );
    assert!(matches!(
        result
            .as_ref()
            .err()
            .and_then(crate::pixel_fixtures::bitmap_error),
        Some(BitmapError::UnsupportedOperation(
            zencodec::UnsupportedOperation::PixelFormat
        ))
    ));
}

#[cfg(feature = "tga")]
#[test]
fn detect_format_tga() {
    let pixels = vec![255u8, 0, 0, 0, 255, 0];
    let encoded = crate::pixel_fixtures::encode_tga(
        &pixels,
        2,
        1,
        zenpixels::SampleLayout::RGB8,
        Unstoppable,
    )
    .unwrap();
    assert_eq!(detect_format(&encoded), Some(ImageFormat::Tga));
}

#[cfg(feature = "tga")]
#[test]
fn tga_auto_detect_decode() {
    let pixels = vec![255u8, 0, 0, 0, 255, 0];
    let encoded = crate::pixel_fixtures::encode_tga(
        &pixels,
        2,
        1,
        zenpixels::SampleLayout::RGB8,
        Unstoppable,
    )
    .unwrap();
    // decode() should auto-detect TGA from header heuristics and dispatch
    let decoded = decode(&encoded, Unstoppable).unwrap();
    assert_eq!(decoded.format().layout(), zenpixels::SampleLayout::RGB8);
    assert_eq!(
        decoded.as_view().as_contiguous_bytes().unwrap(),
        &pixels[..]
    );
}

// ── HDR roundtrip tests ────────────────────────────────────────────

/// Helper: build f32 RGB pixel bytes from f32 triples.
#[cfg(feature = "hdr")]
fn make_rgbf32_pixels(values: &[(f32, f32, f32)]) -> Vec<u8> {
    let mut out = Vec::with_capacity(values.len() * 12);
    for &(r, g, b) in values {
        out.extend_from_slice(&r.to_le_bytes());
        out.extend_from_slice(&g.to_le_bytes());
        out.extend_from_slice(&b.to_le_bytes());
    }
    out
}

/// Helper: read f32 RGB triples from pixel bytes.
#[cfg(feature = "hdr")]
fn read_rgbf32_pixels(data: &[u8]) -> Vec<(f32, f32, f32)> {
    data.as_chunks::<12>()
        .0
        .iter()
        .map(|chunk| {
            let r = f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
            let g = f32::from_le_bytes([chunk[4], chunk[5], chunk[6], chunk[7]]);
            let b = f32::from_le_bytes([chunk[8], chunk[9], chunk[10], chunk[11]]);
            (r, g, b)
        })
        .collect()
}

/// Assert two f32 values are within RGBE precision (~1% per channel).
#[cfg(feature = "hdr")]
fn assert_f32_close(actual: f32, expected: f32, label: &str) {
    let eps = 0.02 * expected.abs().max(0.01);
    assert!(
        (actual - expected).abs() <= eps,
        "{label}: expected {expected}, got {actual} (eps={eps})"
    );
}

#[cfg(feature = "hdr")]
#[test]
fn hdr_roundtrip_rgbf32() {
    let values = vec![
        (1.0, 0.5, 0.25),
        (0.0, 0.0, 0.0),
        (2.0, 3.0, 4.0),
        (0.1, 0.2, 0.3),
        (100.0, 200.0, 50.0),
        (0.001, 0.002, 0.003),
        (10.0, 10.0, 10.0),
        (0.5, 0.5, 0.5),
        // 2 more to make a 5x2 image (width < 8, flat path)
        (1.0, 1.0, 1.0),
        (0.75, 0.75, 0.75),
    ];
    let pixels = make_rgbf32_pixels(&values);
    let encoded = crate::pixel_fixtures::encode_hdr(
        &pixels,
        5,
        2,
        zenpixels::SampleLayout::RGBF32,
        Unstoppable,
    )
    .unwrap();
    let decoded = decode_hdr(&encoded, &HdrDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!(decoded.width(), 5);
    assert_eq!(decoded.height(), 2);
    assert_eq!(decoded.format().layout(), zenpixels::SampleLayout::RGBF32);

    let result = read_rgbf32_pixels(decoded.as_view().as_contiguous_bytes().unwrap());
    for (i, (&(er, eg, eb), &(ar, ag, ab))) in values.iter().zip(result.iter()).enumerate() {
        if er == 0.0 && eg == 0.0 && eb == 0.0 {
            assert_eq!(ar, 0.0, "pixel {i} R");
            assert_eq!(ag, 0.0, "pixel {i} G");
            assert_eq!(ab, 0.0, "pixel {i} B");
        } else {
            assert_f32_close(ar, er, &format!("pixel {i} R"));
            assert_f32_close(ag, eg, &format!("pixel {i} G"));
            assert_f32_close(ab, eb, &format!("pixel {i} B"));
        }
    }
}

#[cfg(feature = "hdr")]
#[test]
fn hdr_1x1() {
    let pixels = make_rgbf32_pixels(&[(1.0, 2.0, 3.0)]);
    let encoded = crate::pixel_fixtures::encode_hdr(
        &pixels,
        1,
        1,
        zenpixels::SampleLayout::RGBF32,
        Unstoppable,
    )
    .unwrap();
    let decoded = decode_hdr(&encoded, &HdrDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!(decoded.width(), 1);
    assert_eq!(decoded.height(), 1);
    assert_eq!(decoded.format().layout(), zenpixels::SampleLayout::RGBF32);
    let result = read_rgbf32_pixels(decoded.as_view().as_contiguous_bytes().unwrap());
    assert_f32_close(result[0].0, 1.0, "R");
    assert_f32_close(result[0].1, 2.0, "G");
    assert_f32_close(result[0].2, 3.0, "B");
}

#[cfg(feature = "hdr")]
#[test]
fn hdr_wide_image() {
    // Width=64, height=2 -- exercises the new-style RLE path (width >= 8)
    let mut values = Vec::with_capacity(128);
    for i in 0..128 {
        let v = (i as f32 + 1.0) * 0.1;
        values.push((v, v * 0.5, v * 0.25));
    }
    let pixels = make_rgbf32_pixels(&values);
    let encoded = crate::pixel_fixtures::encode_hdr(
        &pixels,
        64,
        2,
        zenpixels::SampleLayout::RGBF32,
        Unstoppable,
    )
    .unwrap();
    let decoded = decode_hdr(&encoded, &HdrDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!(decoded.width(), 64);
    assert_eq!(decoded.height(), 2);

    let result = read_rgbf32_pixels(decoded.as_view().as_contiguous_bytes().unwrap());
    assert_eq!(result.len(), 128);
    for (i, (&(er, eg, eb), &(ar, ag, ab))) in values.iter().zip(result.iter()).enumerate() {
        assert_f32_close(ar, er, &format!("pixel {i} R"));
        assert_f32_close(ag, eg, &format!("pixel {i} G"));
        assert_f32_close(ab, eb, &format!("pixel {i} B"));
    }
}

#[cfg(feature = "hdr")]
#[test]
fn hdr_decode_empty() {
    let result = decode_hdr(&[], &HdrDecoderConfig::new(), Unstoppable);
    assert!(result.is_err());
}

#[cfg(feature = "hdr")]
#[test]
fn hdr_decode_truncated() {
    // Valid magic but truncated before resolution line
    let result = decode_hdr(b"#?RADIANCE\n", &HdrDecoderConfig::new(), Unstoppable);
    assert!(result.is_err());
}

#[cfg(feature = "hdr")]
#[test]
fn hdr_limits_reject() {
    let pixels = make_rgbf32_pixels(&vec![(1.0, 1.0, 1.0); 100]);
    let encoded = crate::pixel_fixtures::encode_hdr(
        &pixels,
        10,
        10,
        zenpixels::SampleLayout::RGBF32,
        Unstoppable,
    )
    .unwrap();
    let limits = Limits {
        max_pixels: Some(50),
        ..Default::default()
    };
    let result = decode_hdr(
        &encoded,
        &HdrDecoderConfig::new().with_limits(limits),
        Unstoppable,
    );
    assert!(matches!(
        result
            .as_ref()
            .err()
            .and_then(crate::pixel_fixtures::bitmap_error),
        Some(BitmapError::LimitExceeded(_))
    ));
}

#[cfg(feature = "hdr")]
#[test]
fn detect_format_hdr() {
    let pixels = make_rgbf32_pixels(&[(1.0, 1.0, 1.0)]);
    let encoded = crate::pixel_fixtures::encode_hdr(
        &pixels,
        1,
        1,
        zenpixels::SampleLayout::RGBF32,
        Unstoppable,
    )
    .unwrap();
    assert_eq!(detect_format(&encoded), Some(ImageFormat::Hdr));

    // Also test raw magic bytes
    assert_eq!(
        detect_format(b"#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n"),
        Some(ImageFormat::Hdr)
    );
    assert_eq!(
        detect_format(b"#?RGBE\nFORMAT=32-bit_rle_rgbe\n"),
        Some(ImageFormat::Hdr)
    );
}

#[cfg(feature = "hdr")]
#[test]
fn hdr_auto_detect_decode() {
    let pixels = make_rgbf32_pixels(&[(0.5, 1.0, 1.5)]);
    let encoded = crate::pixel_fixtures::encode_hdr(
        &pixels,
        1,
        1,
        zenpixels::SampleLayout::RGBF32,
        Unstoppable,
    )
    .unwrap();
    // decode() should auto-detect HDR from magic and dispatch
    let decoded = decode(&encoded, Unstoppable).unwrap();
    assert_eq!(decoded.format().layout(), zenpixels::SampleLayout::RGBF32);
    let result = read_rgbf32_pixels(decoded.as_view().as_contiguous_bytes().unwrap());
    assert_f32_close(result[0].0, 0.5, "R");
    assert_f32_close(result[0].1, 1.0, "G");
    assert_f32_close(result[0].2, 1.5, "B");
}

#[cfg(feature = "hdr")]
#[test]
fn hdr_encode_rgb8() {
    // Test Rgb8 -> HDR -> decode roundtrip
    let rgb8_pixels = vec![255u8, 128, 64, 0, 0, 0, 200, 100, 50];
    let encoded = crate::pixel_fixtures::encode_hdr(
        &rgb8_pixels,
        3,
        1,
        zenpixels::SampleLayout::RGB8,
        Unstoppable,
    )
    .unwrap();
    let decoded = decode_hdr(&encoded, &HdrDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!(decoded.format().layout(), zenpixels::SampleLayout::RGBF32);
    let result = read_rgbf32_pixels(decoded.as_view().as_contiguous_bytes().unwrap());

    // First pixel: 255/255=1.0, 128/255~0.502, 64/255~0.251
    assert_f32_close(result[0].0, 1.0, "px0 R");
    assert_f32_close(result[0].1, 128.0 / 255.0, "px0 G");
    assert_f32_close(result[0].2, 64.0 / 255.0, "px0 B");

    // Second pixel: all zero
    assert_eq!(result[1].0, 0.0);
    assert_eq!(result[1].1, 0.0);
    assert_eq!(result[1].2, 0.0);

    // Third pixel: 200/255, 100/255, 50/255
    assert_f32_close(result[2].0, 200.0 / 255.0, "px2 R");
    assert_f32_close(result[2].1, 100.0 / 255.0, "px2 G");
    assert_f32_close(result[2].2, 50.0 / 255.0, "px2 B");
}

#[cfg(feature = "hdr")]
#[test]
fn hdr_encode_unsupported_layout() {
    let result = crate::pixel_fixtures::encode_hdr(
        &[0u8; 4],
        1,
        1,
        zenpixels::SampleLayout::RGBA8,
        Unstoppable,
    );
    assert!(matches!(
        result
            .as_ref()
            .err()
            .and_then(crate::pixel_fixtures::bitmap_error),
        Some(BitmapError::UnsupportedOperation(
            zencodec::UnsupportedOperation::PixelFormat
        ))
    ));
}

#[cfg(feature = "hdr")]
#[test]
fn hdr_cancellation() {
    struct AlreadyStopped;
    impl enough::Stop for AlreadyStopped {
        fn check(&self) -> core::result::Result<(), enough::StopReason> {
            Err(enough::StopReason::Cancelled)
        }
    }

    // Encode should cancel
    let pixels = make_rgbf32_pixels(&vec![(1.0, 1.0, 1.0); 100]);
    let result = crate::pixel_fixtures::encode_hdr(
        &pixels,
        10,
        10,
        zenpixels::SampleLayout::RGBF32,
        AlreadyStopped,
    );
    assert!(matches!(
        result
            .as_ref()
            .err()
            .and_then(crate::pixel_fixtures::bitmap_error),
        Some(BitmapError::Cancelled(_))
    ));

    // Decode should cancel (use a valid encoded file)
    let encoded = crate::pixel_fixtures::encode_hdr(
        &pixels,
        10,
        10,
        zenpixels::SampleLayout::RGBF32,
        Unstoppable,
    )
    .unwrap();
    let result = decode_hdr(&encoded, &HdrDecoderConfig::new(), AlreadyStopped);
    assert!(matches!(
        result
            .as_ref()
            .err()
            .and_then(crate::pixel_fixtures::bitmap_error),
        Some(BitmapError::Cancelled(_))
    ));
}

#[cfg(feature = "hdr")]
#[test]
fn hdr_1000x1000_roundtrip() {
    let w = 1000u32;
    let h = 1000u32;
    let pixels: Vec<u8> = (0..w * h)
        .flat_map(|i| {
            let v = (i % 1000) as f32 / 1000.0;
            let mut p = [0u8; 12];
            p[0..4].copy_from_slice(&v.to_le_bytes());
            p[4..8].copy_from_slice(&(v * 0.5).to_le_bytes());
            p[8..12].copy_from_slice(&(v * 0.25).to_le_bytes());
            p
        })
        .collect();
    let encoded = crate::pixel_fixtures::encode_hdr(
        &pixels,
        w,
        h,
        zenpixels::SampleLayout::RGBF32,
        Unstoppable,
    )
    .unwrap();
    let decoded = decode_hdr(&encoded, &HdrDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!(decoded.width(), w);
    assert_eq!(decoded.height(), h);
}

#[cfg(feature = "pnm")]
#[test]
fn deep_pnm_limits_count_both_sample_bytes() {
    let limits = zenbitmaps::Limits {
        max_memory_bytes: Some(3),
        ..Default::default()
    };
    let fixtures = [
        b"P2\n2 1\n1023\n0 1023\n".to_vec(),
        [b"P5\n2 1\n1023\n".as_slice(), &[0, 0, 3, 255]].concat(),
        [
            b"P7\nWIDTH 2\nHEIGHT 1\nDEPTH 1\nMAXVAL 1023\nENDHDR\n".as_slice(),
            &[0, 0, 3, 255],
        ]
        .concat(),
    ];
    for input in fixtures {
        let error = zenbitmaps::decode_with_limits(&input, &limits, Unstoppable).unwrap_err();
        assert!(
            matches!(error.error(), BitmapError::LimitExceeded(_)),
            "{error}"
        );
    }
}

#[cfg(feature = "pnm")]
#[test]
fn deep_pam_normalizes_all_channels_and_roundtrips() {
    for maxval in [256_u32, 1023, 4095, 65535] {
        for (channels, layout) in [
            (1, zenpixels::SampleLayout::GRAY16),
            (3, zenpixels::SampleLayout::RGB16),
            (4, zenpixels::SampleLayout::RGBA16),
        ] {
            let values: Vec<u16> = (0..channels * 4)
                .map(|i| (i * maxval / (channels * 4 - 1)) as u16)
                .collect();
            let mut input =
                format!("P7\nWIDTH 2\nHEIGHT 2\nDEPTH {channels}\nMAXVAL {maxval}\nENDHDR\n")
                    .into_bytes();
            input.extend(values.iter().flat_map(|v| v.to_be_bytes()));
            let decoded = decode(&input, Unstoppable).unwrap();
            assert_eq!(decoded.format().layout(), layout);
            let expected: Vec<u8> = values
                .iter()
                .flat_map(|v| {
                    (((u32::from(*v) * 65535 + maxval / 2) / maxval) as u16).to_ne_bytes()
                })
                .collect();
            assert_eq!(
                decoded.as_view().as_contiguous_bytes().unwrap(),
                expected,
                "maxval={maxval} channels={channels}"
            );
            let pam = encode_pnm(
                decoded.as_view(),
                &PnmEncoderConfig::new().with_variant(zenbitmaps::PnmVariant::Pam),
                Unstoppable,
            )
            .unwrap();
            assert_eq!(
                decode(&pam, Unstoppable)
                    .unwrap()
                    .as_view()
                    .as_contiguous_bytes()
                    .unwrap(),
                expected
            );
        }
    }
}
