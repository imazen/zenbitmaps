# zenpnm

Pure safe-Rust **PNM/PAM/PFM-only** façade re-exporting the Netpbm (PBM, PGM,
PPM, PAM) and floating-point PFM codec from
[zenbitmaps](https://github.com/imazen/zenbitmaps) (exact same code and API,
configured via `PnmEncoderConfig` / `PnmDecoderConfig` over `zenpixels` views
and buffers).

PNM and PFM are built directly into `zenbitmaps` (`features = ["pnm"]`)
alongside BMP, ICO, farbfeld, QOI, TGA, and Radiance HDR — if you already use
`zenbitmaps` or want other bitmap formats, use `zenbitmaps` directly.

```toml
[dependencies]
zenpnm = "0.2"
```

```rust
use zenpnm::{
    DecoderConfig, EncoderConfig, PnmDecoderConfig, PnmEncoderConfig, PnmTransfer, PnmVariant,
    Unstoppable,
    zenpixels::{PixelFormat, PixelView},
};

let rgb = [20, 70, 99, 40, 80, 190];
let format = PixelFormat::RGB8_SRGB;
let view = PixelView::from_bytes(&rgb, 2, 1, &format)?;
let file = PnmEncoderConfig::new()
    .with_variant(PnmVariant::BinaryPpm)
    .encode(view)?;
let image = PnmDecoderConfig::new()
    .with_integer_transfer(PnmTransfer::Srgb)
    .decode(file.data())?;
assert_eq!(image.pixels().row(0), &rgb);
assert_eq!(image.pixel_format(), &format);

// Zero-copy borrow for binary P5/P6/P7 with MAXVAL=255:
let borrowed = zenpnm::pnm::decode_borrowed(file.data(), &PnmDecoderConfig::new(), Unstoppable)?;
assert!(borrowed.is_borrowed());

// Canonical packed 8-bit sRGB byte-slice option over the same config:
let from_bytes = PnmEncoderConfig::new().encode_rgb8_srgb(&rgb, 2, 1, Unstoppable)?;
assert_eq!(from_bytes, file.data());
# Ok::<(), Box<dyn std::error::Error>>(())
```

## Supported formats & features

| Variant | Bit depths / samples | Decode | Encode | Streaming / Row IO | Notes |
| --- | --- | --- | --- | --- | --- |
| `P1` PBM (ASCII) | 1-bit bilevel | Yes | Yes | Full-input decode; streaming `RowEncoder` | Exact polarity and line wrapping |
| `P4` PBM (binary) | 1-bit packed | Yes | Yes | Strip incremental/push; streaming `RowEncoder` | Multi-image binary sequences (`decode_next` / `append_frame`) |
| `P2` PGM (ASCII) | `MAXVAL` 1–65535 (8/16-bit) | Yes | Yes | Full-input decode; streaming `RowEncoder` | Full-range normalization; exact codes via `pnm::decode_codes` |
| `P5` PGM (binary) | `MAXVAL` 1–65535 (8/16-bit) | Yes (`pnm::decode_borrowed` zero-copy at `255`) | Yes | Strip incremental/push; streaming `RowEncoder` | Multi-image binary sequences; zero-copy borrow at `MAXVAL=255` |
| `P3` PPM (ASCII) | `MAXVAL` 1–65535 (8/16-bit) | Yes | Yes | Full-input decode; streaming `RowEncoder` | Full-range normalization; exact codes via `pnm::decode_codes` |
| `P6` PPM (binary) | `MAXVAL` 1–65535 (8/16-bit) | Yes (`pnm::decode_borrowed` zero-copy at `255`) | Yes | Strip incremental/push; streaming `RowEncoder` | Multi-image binary sequences; zero-copy borrow at `MAXVAL=255` |
| `P7` PAM (standard) | `MAXVAL` 1–65535 (1–4 ch) | Yes (`pnm::decode_borrowed` zero-copy at `255`) | Yes | Strip incremental/push; streaming `RowEncoder` | Gray, GrayAlpha, RGB, RGBA (`PixelCow::Borrowed` at `MAXVAL=255`); multi-image binary sequences |
| `P7` PAM (arbitrary / wide) | 1–255+ channels | Yes | Yes | Direct `pnm` helpers | `pnm::inspect_pam`, `pnm::decode_pam_codes`, `pnm::decode_pam_next_codes`, `pnm::encode_pam_codes` |
| `Pf` / `PF` PFM | 32-bit float (GrayF32 / RgbF32) | Yes | Yes | Byte-range incremental/push; buffered `RowEncoder` | Normalized to top-down native-endian `f32`; configurable `PfmByteOrder` & `PfmScaleConvention` |

### Options, policies & features

- **Color & lossy opt-in policies:** Choose `PnmTransfer` (`Srgb` default, `Bt709`, `Linear`, `Unknown`) on `PnmDecoderConfig` / `PnmIntegerOptions`. `PnmIntegerOptions` enforces exact normalized samples by default (`PnmSamplePolicy::Exact`); opt into `PnmSamplePolicy::Round` for `MAXVAL` rounding, `PnmAlphaPolicy::Discard` for dropping straight alpha, and `PnmGrayPolicy::WeightedLuma` for BT.601 RGB8-to-PGM reduction. For general lossy pixel-format conversions (such as depth reduction or tone mapping), convert explicitly with `zenpixels-convert` (`ConvertPolicy::codec_fit()`, `ConvertPolicy::permissive()`, or `ConvertPolicy::display_sdr_bt2408()`).
- **Opt-in lossless conversion (`features = ["convert"]`):** Adds `zenpixels-convert` for automatic lossless encode adaptation, dead-lane compaction, and lossless decode format-preference negotiation. Without `convert`, unsupported formats return an error listing the exact accepted native formats and opt-in instructions.
- **PFM options:** `PfmOptions` selects byte order and scale convention (`PfmScaleConvention`) via `PnmEncoderConfig::with_pfm_options`.
- **Limits & cancellation:** Enforces `max_width`, `max_height`, `max_pixels` (120 MP decode default), peak live `max_memory_bytes` (1 GiB decode default; retained + scratch + output on encode), and `enough::Stop` / `SharedPulse`.
- **Cargo features:** Default build is `no_std` + `alloc` with `pnm` and `zencodec` 0.2 traits always included via `zenbitmaps 0.3`. Optional features: `std`, `convert` (automatic lossless pixel conversion), and `inventory` (structural file-region inspection).

See the full [format support matrices](https://github.com/imazen/zenbitmaps/blob/main/docs/format-coverage.md#netpbm-and-pfm-pnm) in `zenbitmaps`.

## Upgrading from 0.1

Version 0.2 requires Rust 1.93. Use `PnmEncoderConfig::new().encode(view)` (or
canonical packed byte-slice helpers `encode_rgb8_srgb` / `encode_rgba8_srgb` /
`encode_gray8_srgb`) and `PnmDecoderConfig::new().decode(&bytes)` (or
`pnm::decode_borrowed` for zero-copy `PixelCow::Borrowed` at `MAXVAL=255`).
`EncoderConfig` / `DecoderConfig` operations return `At<CodecError>` (wrapping
`BitmapError`). For BMP and other bitmap formats, use `zenbitmaps` directly.
The `rgb` and `imgref` features now live on `zenpixels`.

### Production Supply Chain

`zenbitmaps` implements the codec, and `zenpixels` provides the raster
types. The façade enables only `pnm` on its default bitmap dependency.

Dual-licensed under MIT or Apache-2.0.
